//! The ring playfield: eight keys around a circle and touch areas inside it.
//!
//! This is the gameplay object layer for ring-style charts such as Simai. Notes keep the structure chart authors
//! edit (a slide keeps its head, path segments, wait and duration), while geometry such as the exact slide path is
//! derived data computed by [`crate::geometry`].

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;
use urg_core::{Rational, Span};

use crate::extension::Extensions;
use crate::id::ObjectId;

/// One of the eight keys on the ring, numbered 1 to 8 clockwise from the top right.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct Key(u8);

/// A key number outside 1 to 8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
#[error("key {0} is not between 1 and 8")]
pub struct InvalidKey(pub u8);

impl Key {
    /// Key 1, at the top right.
    pub const FIRST: Self = Self(1);

    /// Creates a key from its number.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidKey`] when `number` is not between 1 and 8.
    pub fn new(number: u8) -> Result<Self, InvalidKey> {
        if (1..=8).contains(&number) {
            Ok(Self(number))
        } else {
            Err(InvalidKey(number))
        }
    }

    /// Returns the key number, 1 to 8.
    pub fn number(self) -> u8 {
        self.0
    }

    /// Returns the key `steps` positions clockwise (negative values go counter-clockwise).
    #[must_use]
    pub fn rotate(self, steps: i32) -> Self {
        let index = (i32::from(self.0) - 1 + steps.rem_euclid(8)).rem_euclid(8);
        Self(u8::try_from(index + 1).unwrap_or(1))
    }

    /// Returns the number of clockwise steps from `self` to `other`, from 0 to 7.
    pub fn clockwise_distance(self, other: Self) -> u8 {
        (other.0 + 8 - self.0) % 8
    }

    /// Returns `true` for keys 1, 2, 7 and 8, the upper half of the ring.
    pub fn is_upper_half(self) -> bool {
        matches!(self.0, 1 | 2 | 7 | 8)
    }
}

impl fmt::Display for Key {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Self::new(u8::deserialize(deserializer)?).map_err(serde::de::Error::custom)
    }
}

/// The ring of touch areas a touch note sits in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum TouchGroup {
    /// The outer ring next to the keys.
    A,
    /// The inner ring.
    B,
    /// The center.
    C,
    /// The outer ring between the keys.
    D,
    /// The ring between B and D.
    E,
}

/// A touch area, such as `B3` or the center `C`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TouchArea {
    group: TouchGroup,
    index: u8,
}

/// A touch area name that is not one of `A1`–`A8`, `B1`–`B8`, `C`, `D1`–`D8` or `E1`–`E8`.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("`{0}` is not a touch area")]
pub struct InvalidTouchArea(pub String);

impl TouchArea {
    /// The center area.
    pub const CENTER: Self = Self {
        group: TouchGroup::C,
        index: 0,
    };

    /// Number of distinct touch areas, including one shared center.
    pub const COUNT: usize = 33;

    /// Index into a table in the order of [`Self::all`].
    pub fn ordinal(self) -> usize {
        let index = usize::from(self.index.max(1) - 1);
        match self.group {
            TouchGroup::A => index,
            TouchGroup::B => 8 + index,
            TouchGroup::C => 16,
            TouchGroup::D => 17 + index,
            TouchGroup::E => 25 + index,
        }
    }

    /// All 33 touch areas in group and index order. The center occurs once.
    pub fn all() -> impl Iterator<Item = Self> {
        use TouchGroup::{A, B, C, D, E};

        [A, B, C, D, E].into_iter().flat_map(|group| {
            let indices = if group == C { 0..=0 } else { 1..=8 };
            indices.map(move |index| Self { group, index })
        })
    }

    /// Creates an area. The center ignores `index`; other groups need 1 to 8.
    ///
    /// # Errors
    ///
    /// Returns [`InvalidTouchArea`] for an index outside 1 to 8.
    pub fn new(group: TouchGroup, index: u8) -> Result<Self, InvalidTouchArea> {
        match group {
            TouchGroup::C => Ok(Self::CENTER),
            _ if (1..=8).contains(&index) => Ok(Self { group, index }),
            _ => Err(InvalidTouchArea(format!("{group:?}{index}"))),
        }
    }

    /// Returns the group.
    pub fn group(self) -> TouchGroup {
        self.group
    }

    /// Returns the index, 1 to 8, or 0 for the center.
    pub fn index(self) -> u8 {
        self.index
    }
}

impl fmt::Display for TouchArea {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.group {
            TouchGroup::C => f.write_str("C"),
            group => write!(f, "{group:?}{}", self.index),
        }
    }
}

impl FromStr for TouchArea {
    type Err = InvalidTouchArea;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || InvalidTouchArea(text.to_owned());
        let mut chars = text.chars();
        let group = match chars.next() {
            Some('A') => TouchGroup::A,
            Some('B') => TouchGroup::B,
            Some('C') => {
                return if chars.as_str().is_empty() {
                    Ok(Self::CENTER)
                } else {
                    Err(invalid())
                };
            }
            Some('D') => TouchGroup::D,
            Some('E') => TouchGroup::E,
            _ => return Err(invalid()),
        };
        let index: u8 = chars.as_str().parse().map_err(|_| invalid())?;
        Self::new(group, index).map_err(|_| invalid())
    }
}

impl Serialize for TouchArea {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for TouchArea {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?
            .parse()
            .map_err(serde::de::Error::custom)
    }
}

/// Flags that change how a note is judged or scored.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(default)]
pub struct NoteModifiers {
    /// A break note, worth more score and judged more strictly.
    #[serde(skip_serializing_if = "is_false")]
    pub is_break: bool,
    /// An EX note, which turns any hit within the judgment window into the best judgment.
    #[serde(skip_serializing_if = "is_false")]
    pub is_ex: bool,
    /// A mine that must not be touched (MajSimai `m`).
    #[serde(skip_serializing_if = "is_false")]
    pub is_mine: bool,
}

fn is_false(value: &bool) -> bool {
    !*value
}

impl NoteModifiers {
    /// Returns `true` when no flag is set.
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// How a tap is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum TapStyle {
    /// A round tap.
    #[default]
    Ring,
    /// A star, like a slide head without a slide (Simai `$`).
    Star,
    /// A spinning star (Simai `$$`).
    RotatingStar,
}

/// What the player sees and hits at the start of a slide.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum SlideHead {
    /// A star that is hit like a tap. This is the default.
    #[default]
    Star,
    /// A round tap instead of a star (Simai `@`).
    Tap,
    /// No head. The slide fades in, or appears at once when `fade_in` is `false` (Simai `?` and `!`).
    Hidden {
        /// Whether the slide fades in before it starts.
        fade_in: bool,
    },
}

/// The shape of one segment of a slide path.
///
/// Directions are absolute (clockwise as seen by the player). Formats whose syntax depends on the start key, such
/// as the Simai `<` and `>` arcs, translate to and from these values in their adapters.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum SlideShape {
    /// A straight line between the two keys (Simai `-`).
    Straight,
    /// Along the outer ring (Simai `^`, `<` and `>`). An arc that starts and ends on the same key is a full circle.
    Arc {
        /// Whether the arc goes clockwise.
        clockwise: bool,
    },
    /// Into the center and back out (Simai `v`).
    ThroughCenter,
    /// Around the center on a small circle (Simai `p` and `q`): Slide Code circle 0, joined and left along the
    /// lines that touch it. A loop that would end where it started goes once around, as in MajdataPlay.
    CenterLoop {
        /// Whether the loop goes clockwise.
        clockwise: bool,
    },
    /// Around a larger circle that passes through the center (Simai `pp` and `qq`): the Slide Code side circle whose
    /// direction is 67.5° from the start key against the way of travel, circle 3 for `1pp` and circle 8 for `1qq`.
    /// A loop that would turn less than 90° goes once more around, as in MajdataPlay.
    WideLoop {
        /// Whether the loop goes clockwise.
        clockwise: bool,
    },
    /// A zigzag through the center (Simai `s`, and `z` for the mirrored form): to the `B` node two keys
    /// counterclockwise from the start key (clockwise for `z`), straight through the center to the `B` node two keys
    /// the other way, then to the end key.
    Zigzag {
        /// Whether this is the mirrored form.
        mirrored: bool,
    },
    /// A straight line to the [`SlideSegment::via`] key, then another to the end key (Simai `V`).
    ViaKey,
    /// Three straight lines fanning out to the end key and its two neighbors (Simai `w`).
    Fan,
    /// A path made of [`PathStep`]s that runs from the start key to the end key (MajSimai Slide Code such as
    /// `1A357K1`).
    Code {
        /// The steps between the start key and the end key, in order.
        steps: Vec<PathStep>,
    },
}

/// One step of a [`SlideShape::Code`] path.
///
/// The nodes and circles follow MajSimai's Slide Code. With the judgment line as radius 1, an `A` node is the key of
/// the same number, a `B` node lies at radius √2 − 1 in the direction of that key, and `C` is the center. Circle 0 is
/// the circle of radius cos 67.5° around the center, circle 9 is the judgment line, and circles 1 to 8 have radius
/// (cos 22.5°) / 2 with their centers that far from the center, circle `n` at 45° × (`n` − 1) clockwise from the
/// top, so each passes through the center.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case", tag = "step")]
pub enum PathStep {
    /// A straight line to an `A` or `B` area node, or to the center `C`.
    Node {
        /// The node, `A1` to `A8`, `B1` to `B8` or `C`.
        area: TouchArea,
    },
    /// Around a circle, from where the path reaches it to where it leaves toward the next step. Two turns around the
    /// same circle in a row make a full circle.
    Turn {
        /// The circle, 0 to 9.
        #[cfg_attr(feature = "schema", schemars(range(max = 9)))]
        circle: u8,
        /// Whether the turn goes clockwise (Slide Code `Q`) rather than counterclockwise (`P`).
        clockwise: bool,
    },
}

impl PathStep {
    /// The number of the largest circle.
    pub const MAX_CIRCLE: u8 = 9;

    /// Returns whether the step names a node or circle that exists.
    pub fn is_valid(self) -> bool {
        match self {
            Self::Node { area } => matches!(area.group(), TouchGroup::A | TouchGroup::B | TouchGroup::C),
            Self::Turn { circle, .. } => circle <= Self::MAX_CIRCLE,
        }
    }
}

/// One segment of a slide path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SlideSegment {
    /// The shape of the segment.
    #[serde(flatten)]
    pub shape: SlideShape,
    /// The key where the segment ends. The next segment starts here.
    pub end: Key,
    /// The intermediate key of a [`SlideShape::ViaKey`] segment.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub via: Option<Key>,
}

/// How long a slide takes to move along its path.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SlideDuration {
    /// One length for the whole path, shared by the segments in proportion to their lengths.
    Total(Span),
    /// One length per segment, in order.
    PerSegment(Vec<Span>),
}

impl SlideDuration {
    /// Returns the total length in seconds when the movement starts at beat `start`.
    ///
    /// Each per-segment span starts where the previous one ends, so a length in beats follows the tempo changes
    /// that fall inside its own segment.
    ///
    /// # Errors
    ///
    /// Returns an error when the exact result does not fit.
    pub fn total_seconds(&self, start: Rational, tempo: &urg_core::TempoMap) -> Result<Rational, urg_core::TempoError> {
        match self {
            Self::Total(span) => span.seconds_from(start, tempo),
            Self::PerSegment(spans) => {
                let mut total = Rational::ZERO;
                let mut from = start;
                for span in spans {
                    total = total.checked_add(span.seconds_from(from, tempo)?)?;
                    from = span.end_beat(from, tempo)?;
                }
                Ok(total)
            }
        }
    }
}

/// One path of a slide. Several tracks can share a head (Simai `*`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SlideTrack {
    /// The path segments. The first starts at the slide's key.
    pub segments: Vec<SlideSegment>,
    /// The time between the head and the start of the movement.
    pub wait: Span,
    /// The time the movement takes.
    pub duration: SlideDuration,
    /// Flags of the path itself, such as a break slide.
    #[serde(default, skip_serializing_if = "NoteModifiers::is_empty")]
    pub modifiers: NoteModifiers,
}

impl SlideTrack {
    /// Returns the wait and the movement in seconds for a head at beat `head`.
    ///
    /// The wait starts at the head and the movement starts where the wait ends.
    ///
    /// # Errors
    ///
    /// Returns an error when the exact result does not fit.
    pub fn seconds(
        &self,
        head: Rational,
        tempo: &urg_core::TempoMap,
    ) -> Result<(Rational, Rational), urg_core::TempoError> {
        let wait = self.wait.seconds_from(head, tempo)?;
        let moving = self.wait.end_beat(head, tempo)?;
        Ok((wait, self.duration.total_seconds(moving, tempo)?))
    }
}

/// The kind of a ring note and its kind-specific data.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case", tag = "type")]
pub enum RingNoteKind {
    /// A tap on a key.
    Tap {
        /// The key.
        key: Key,
        /// How the tap is drawn.
        #[serde(default, skip_serializing_if = "is_default_style")]
        style: TapStyle,
    },
    /// A hold on a key.
    Hold {
        /// The key.
        key: Key,
        /// How long the key is held. A zero length is allowed and is drawn as a short hold.
        duration: Span,
    },
    /// A tap in a touch area.
    Touch {
        /// The touch area.
        area: TouchArea,
        /// Whether a firework plays when the touch is hit.
        #[serde(default, skip_serializing_if = "is_false")]
        firework: bool,
    },
    /// A hold in a touch area.
    TouchHold {
        /// The touch area.
        area: TouchArea,
        /// How long the area is held.
        duration: Span,
        /// Whether a firework plays when the hold ends.
        #[serde(default, skip_serializing_if = "is_false")]
        firework: bool,
    },
    /// A head on a key with one or more paths to follow.
    Slide {
        /// The key where the head sits and every track starts.
        key: Key,
        /// What the head looks like.
        #[serde(default)]
        head: SlideHead,
        /// The paths.
        tracks: Vec<SlideTrack>,
    },
    /// Text in a source format that the importer could not model. The format it came from writes it back unchanged;
    /// other formats skip it and say so in the conversion report.
    Raw {
        /// The format ID, such as `simai`.
        format: String,
        /// The original text.
        text: String,
    },
}

fn is_default_style(style: &TapStyle) -> bool {
    *style == TapStyle::Ring
}

/// A note on the ring playfield.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RingNote {
    /// The stable ID.
    pub id: ObjectId,
    /// The beat where the note is hit (for a slide, where its head is hit).
    pub beat: Rational,
    /// The kind of note.
    #[serde(flatten)]
    pub kind: RingNoteKind,
    /// Flags of the note (for a slide, of its head).
    #[serde(default, skip_serializing_if = "NoteModifiers::is_empty")]
    pub modifiers: NoteModifiers,
    /// Extension data.
    #[serde(default, skip_serializing_if = "Extensions::is_empty")]
    pub extensions: Extensions,
}

/// Which notes a scroll speed change applies to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SpeedTarget {
    /// How fast notes approach (MajSimai `<HS*x>`).
    Notes,
    /// How fast slide paths appear (MajSimai `<SV*x>`).
    Slides,
}

/// A visual speed multiplier that takes effect at a beat. It changes only how notes move, not when they are judged.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct SpeedChange {
    /// Where the multiplier takes effect.
    pub beat: Rational,
    /// What the multiplier applies to.
    pub target: SpeedTarget,
    /// The multiplier. 1 is the player's chosen speed.
    pub multiplier: Rational,
}

/// The ring playfield of a chart.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct RingPlayfield {
    /// The notes, sorted by beat. Notes on the same beat keep the order the author wrote them in.
    pub notes: Vec<RingNote>,
    /// Visual speed changes, sorted by beat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speed_changes: Vec<SpeedChange>,
}

impl RingPlayfield {
    /// The multiplier for `target` in effect at `beat` (D351): that of the change with the greatest beat at or
    /// before it, the one listed last among changes on the same beat, or 1 before any change. The list is meant to
    /// be sorted, but this does not rely on it, so every reader agrees on a list that is not.
    pub fn speed_at(&self, target: SpeedTarget, beat: Rational) -> Rational {
        let mut found: Option<&SpeedChange> = None;
        for change in &self.speed_changes {
            if change.target == target && change.beat <= beat && found.is_none_or(|kept| change.beat >= kept.beat) {
                found = Some(change);
            }
        }
        found.map_or(Rational::ONE, |change| change.multiplier)
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for Key {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "Key".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "An outer key, numbered 1 to 8 clockwise from the top right.",
            "type": "integer",
            "minimum": 1,
            "maximum": 8
        })
    }
}

#[cfg(feature = "schema")]
impl schemars::JsonSchema for TouchArea {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        "TouchArea".into()
    }

    fn json_schema(_: &mut schemars::SchemaGenerator) -> schemars::Schema {
        schemars::json_schema!({
            "description": "A touch area: `A1`-`A8`, `B1`-`B8`, `C`, `D1`-`D8` or `E1`-`E8`.",
            "type": "string",
            "pattern": "^([ABDE][1-8]|C)$"
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slide_lengths_in_beats_start_where_the_movement_starts() {
        // 120 BPM until beat 2, then 60 BPM: a beat lasts 1/2 s before the change and 1 s after it.
        let tempo = urg_core::TempoMap::new(vec![
            urg_core::TempoChange {
                beat: Rational::ZERO,
                bpm: Rational::from_integer(120),
            },
            urg_core::TempoChange {
                beat: Rational::from_integer(2),
                bpm: Rational::from_integer(60),
            },
        ])
        .unwrap();
        let segment = SlideSegment {
            shape: SlideShape::Straight,
            end: Key::new(5).unwrap(),
            via: None,
        };
        let beats = |count| Span::Beats(Rational::from_integer(count));
        let track = |duration| SlideTrack {
            segments: vec![segment.clone(), segment.clone()],
            wait: beats(1),
            duration,
            modifiers: NoteModifiers::default(),
        };
        // The movement starts at beat 2, after the change, so its two beats take 2 s.
        let total = track(SlideDuration::Total(beats(2)));
        assert_eq!(
            total.seconds(Rational::ONE, &tempo).unwrap(),
            (Rational::new(1, 2).unwrap(), Rational::from_integer(2))
        );
        // From a head at beat 0 the movement starts at beat 1: one beat before the change and one after it.
        assert_eq!(
            total.seconds(Rational::ZERO, &tempo).unwrap().1,
            Rational::new(3, 2).unwrap()
        );
        // Each segment starts where the one before it ends.
        let per_segment = track(SlideDuration::PerSegment(vec![beats(1), beats(1)]));
        assert_eq!(
            per_segment.seconds(Rational::ZERO, &tempo).unwrap().1,
            Rational::new(3, 2).unwrap()
        );
    }

    #[test]
    fn keys_rotate_around_the_ring() {
        let key = Key::new(8).unwrap();
        assert_eq!(key.rotate(1).number(), 1);
        assert_eq!(key.rotate(-8).number(), 8);
        // Any number of steps, as a mod or a script can give, goes round without overflowing.
        assert_eq!(key.rotate(i32::MAX).number(), 7);
        assert_eq!(Key::FIRST.rotate(i32::MIN).number(), 1);
        assert_eq!(Key::new(1).unwrap().clockwise_distance(Key::new(8).unwrap()), 7);
        assert!(Key::new(0).is_err());
        assert!(Key::new(9).is_err());
    }

    #[test]
    fn touch_areas_parse_and_print() {
        for text in ["A1", "B8", "C", "D4", "E2"] {
            assert_eq!(text.parse::<TouchArea>().unwrap().to_string(), text);
        }
        for text in ["A0", "A9", "C1", "F1", "", "B"] {
            assert!(text.parse::<TouchArea>().is_err(), "{text}");
        }
    }

    #[test]
    fn notes_serialize_with_a_type_tag() {
        let note = RingNote {
            id: ObjectId(3),
            beat: Rational::from_integer(2),
            kind: RingNoteKind::Hold {
                key: Key::new(4).unwrap(),
                duration: Span::FixedTempo {
                    beats: Rational::from_integer(1),
                    bpm: Rational::from_integer(120),
                },
            },
            modifiers: NoteModifiers {
                is_break: true,
                ..NoteModifiers::default()
            },
            extensions: Extensions::new(),
        };
        let json = serde_json::to_string(&note).unwrap();
        assert_eq!(
            json,
            concat!(
                r#"{"id":3,"beat":"2","type":"hold","key":4,"duration":{"fixed_tempo":{"beats":"1","bpm":"120"}},"#,
                r#""modifiers":{"is_break":true}}"#
            )
        );
        let back: RingNote = serde_json::from_str(&json).unwrap();
        assert_eq!(back, note);
    }

    #[test]
    fn slide_segments_flatten_their_shape() {
        let segment = SlideSegment {
            shape: SlideShape::Arc { clockwise: true },
            end: Key::new(5).unwrap(),
            via: None,
        };
        let json = serde_json::to_string(&segment).unwrap();
        assert_eq!(json, r#"{"kind":"arc","clockwise":true,"end":5}"#);
        assert_eq!(serde_json::from_str::<SlideSegment>(&json).unwrap(), segment);
    }

    #[test]
    fn the_speed_in_effect_comes_from_the_latest_change_whatever_the_list_order() {
        let change = |beat: i64, target, multiplier: i64| SpeedChange {
            beat: Rational::from_integer(beat),
            target,
            multiplier: Rational::from_integer(multiplier),
        };
        let playfield = RingPlayfield {
            notes: Vec::new(),
            speed_changes: vec![
                change(8, SpeedTarget::Notes, 4),
                change(4, SpeedTarget::Notes, 2),
                change(4, SpeedTarget::Notes, 3),
                change(6, SpeedTarget::Slides, 5),
            ],
        };
        let at = |beat: i64| playfield.speed_at(SpeedTarget::Notes, Rational::from_integer(beat));
        assert_eq!(
            [at(0), at(4), at(7), at(8), at(20)].map(|speed| speed.to_string()),
            ["1", "3", "3", "4", "4"]
        );
        let slides = playfield.speed_at(SpeedTarget::Slides, Rational::from_integer(7));
        assert_eq!(slides, Rational::from_integer(5));
    }
}
