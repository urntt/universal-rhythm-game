//! Changing the properties of every selected note at once (D255), as a property panel with several notes selected
//! does.
//!
//! A [`Change`] names only the properties to set; the rest stay as each note has them. [`change`] turns it into
//! [`Edit`]s for [`Project::apply`](crate::Project::apply), one for each selected note that the change actually
//! alters, so the editor can apply them as one undoable step and say how many notes changed.
//!
//! A property that a note's kind does not have is left alone on that note: a tap style changes only taps, a
//! firework only touches, and a break slide only slides. Turning a line note into a hold needs a note that already
//! has a length; turning a hold into another kind drops its length, as other line notes have none.
//!
//! [`set_length`] gives every selected note the same length in beats (D258), turning notes into holds or back: with
//! a length above 0, taps and line notes of any kind become holds and touches become touch holds; with 0, holds
//! become taps and touch holds become touches. Slides and notes kept as source text keep their own timing.
//!
//! [`adjust`] changes the numbers of selected line notes relative to what each note has (D260), so notes that
//! differ keep their differences: an [`Adjust`] adds to the position, the offset from the line, the opacity and the
//! visible time, and multiplies the speed, the width and the judgment width. Opacity stops at 0 and 255, and the
//! visible time at 0.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::Project;
//! use urg_editor::clipboard::Selection;
//! use urg_editor::properties::{Change, RingChange, change};
//! use urg_urc::ring::{Key, NoteModifiers, RingNote, RingNoteKind, RingPlayfield};
//! use urg_urc::{Chart, Document, ObjectId};
//!
//! let tap = RingNote {
//!     id: ObjectId(1),
//!     beat: Rational::ZERO,
//!     kind: RingNoteKind::Tap { key: Key::new(1)?, style: Default::default() },
//!     modifiers: NoteModifiers::default(),
//!     extensions: Default::default(),
//! };
//! let mut chart = Chart::new("master", Rational::from(120));
//! chart.ring = Some(RingPlayfield { notes: vec![tap], ..Default::default() });
//! let mut document = Document::new();
//! document.charts.push(chart);
//! let mut project = Project::new(document);
//!
//! let selection = Selection { ring_notes: vec![ObjectId(1)], ..Default::default() };
//! let breaks = Change { ring: RingChange { is_break: Some(true), ..Default::default() }, ..Default::default() };
//! let edits = change(project.document().chart("master").unwrap(), &selection, &breaks)?;
//! project.apply("Make breaks", edits)?;
//! assert!(project.ring_note("master", ObjectId(1)).unwrap().modifiers.is_break);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use serde::{Deserialize, Deserializer, Serialize};
use thiserror::Error;
use urg_core::{Rational, RationalError, Span};
use urg_urc::line::{LineNote, LineNoteKind, LineSide};
use urg_urc::ring::{RingNote, RingNoteKind, TapStyle};
use urg_urc::{Chart, ObjectId};

use crate::Edit;
use crate::clipboard::Selection;

/// The properties to set on selected ring notes. `None` leaves a property as each note has it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RingChange {
    /// Whether the notes are breaks. On a slide this is its head; [`RingChange::slide_break`] is its paths.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_break: Option<bool>,
    /// Whether the notes are EX notes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_ex: Option<bool>,
    /// Whether the notes are mines.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_mine: Option<bool>,
    /// Whether every path of the selected slides is a break slide.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub slide_break: Option<bool>,
    /// How the selected taps are drawn.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tap_style: Option<TapStyle>,
    /// Whether the selected touches and touch holds play a firework.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub firework: Option<bool>,
}

/// The properties to set on selected line notes. `None` leaves a property as each note has it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LineChange {
    /// The kind of note. Only a note with a length can become a hold.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub kind: Option<LineNoteKind>,
    /// Which side the notes fall from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub side: Option<LineSide>,
    /// Whether the notes are fake.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub is_fake: Option<bool>,
    /// The position along the line, in canvas units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_x: Option<f64>,
    /// The multiplier on the line's speed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    /// The multiplier on the width.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    /// The multiplier on how far along the line a touch still hits.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub judge_area: Option<f64>,
    /// The offset away from the line, in canvas units.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y_offset: Option<f64>,
    /// How many seconds before its beat a note becomes visible.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_time: Option<f64>,
    /// The opacity, from 0 to 255.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alpha: Option<f64>,
    /// The custom hit sound: a resource path, or `null` (`Some(None)`) for the default sound.
    #[serde(deserialize_with = "present", skip_serializing_if = "Option::is_none")]
    pub hitsound: Option<Option<String>>,
}

/// Reads a field that is present, even as `null`, as `Some`, so `null` can mean "set to nothing".
fn present<'de, D: Deserializer<'de>, T: Deserialize<'de>>(deserializer: D) -> Result<Option<T>, D::Error> {
    T::deserialize(deserializer).map(Some)
}

/// What to set on the selected notes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Change {
    /// What to set on ring notes.
    pub ring: RingChange,
    /// What to set on line notes.
    pub line: LineChange,
}

/// Amounts to add to the numbers of selected line notes. `None` adds nothing.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Additions {
    /// Canvas units along the line, positive to the right.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub position_x: Option<f64>,
    /// Canvas units away from the line.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub y_offset: Option<f64>,
    /// Opacity, from -255 to 255. The result stays from 0 to 255.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub alpha: Option<f64>,
    /// Seconds before its beat that a note becomes visible. The result stays at 0 or more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub visible_time: Option<f64>,
}

/// Factors to multiply the numbers of selected line notes by. `None` keeps a number as it is.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Factors {
    /// The speed multiplier. A negative factor reverses the direction the notes come from.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub speed: Option<f64>,
    /// The width multiplier, 0 or more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub size: Option<f64>,
    /// The judgment width multiplier, 0 or more.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub judge_area: Option<f64>,
}

/// How to change the numbers of the selected line notes relative to their own, as [`adjust`] takes it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Adjust {
    /// What to add.
    pub add: Additions,
    /// What to multiply by.
    pub multiply: Factors,
}

/// Why the change could not be made.
#[derive(Debug, Clone, PartialEq, Error)]
pub enum PropertyError {
    /// A selected ring note is not in the chart.
    #[error("the chart has no ring note {0}")]
    RingNoteNotFound(ObjectId),
    /// A selected line note is not in the chart.
    #[error("the chart has no line note {0}")]
    LineNoteNotFound(ObjectId),
    /// A number is out of range for its property.
    #[error("{property} cannot be {value}: {allowed}")]
    Invalid {
        /// The property, as the JSON names it.
        property: &'static str,
        /// The value given.
        value: f64,
        /// What it may be.
        allowed: &'static str,
    },
    /// A note without a length cannot become a hold.
    #[error("line note {0} has no length, so it cannot become a hold")]
    NoLength(ObjectId),
    /// A length is below 0.
    #[error("a length cannot be negative, as {0} is")]
    NegativeLength(Rational),
    /// The end of a note does not fit.
    #[error("the end of a note is out of range: {0}")]
    End(#[from] RationalError),
}

/// The edits that set `what` on the notes of `selection` in `chart`, as the module describes. Selected lines are
/// left alone; their notes change only when they are selected themselves.
///
/// # Errors
///
/// [`PropertyError::RingNoteNotFound`] and [`PropertyError::LineNoteNotFound`] for a selected note the chart does
/// not have, [`PropertyError::Invalid`] for a number that is not finite, an opacity outside 0 to 255, or a negative
/// size, judgment width or visible time, and [`PropertyError::NoLength`] for a note without a length made a hold.
pub fn change(chart: &Chart, selection: &Selection, what: &Change) -> Result<Vec<Edit>, PropertyError> {
    check(&what.line)?;
    let mut edits = Vec::new();
    for &id in &selection.ring_notes {
        let note = find_ring(chart, id)?;
        let mut changed = note.clone();
        set_ring(&mut changed, &what.ring);
        if changed != *note {
            edits.push(Edit::UpdateRingNote {
                chart: chart.id.clone(),
                note: changed,
            });
        }
    }
    for &id in &selection.line_notes {
        let note = find_line(chart, id)?;
        let mut changed = note.clone();
        set_line(&mut changed, &what.line)?;
        if changed != *note {
            edits.push(Edit::UpdateLineNote {
                chart: chart.id.clone(),
                note: changed,
            });
        }
    }
    Ok(edits)
}

/// The edits that give every selected note of `chart` a length of `beats`, as the module describes. Only notes that
/// change become edits.
///
/// # Errors
///
/// [`PropertyError::NegativeLength`] for a length below 0, [`PropertyError::RingNoteNotFound`] and
/// [`PropertyError::LineNoteNotFound`] for a selected note the chart does not have, and [`PropertyError::End`] when
/// the end of a line note does not fit.
pub fn set_length(chart: &Chart, selection: &Selection, beats: Rational) -> Result<Vec<Edit>, PropertyError> {
    if beats < Rational::ZERO {
        return Err(PropertyError::NegativeLength(beats));
    }
    let is_long = beats > Rational::ZERO;
    let mut edits = Vec::new();
    for &id in &selection.ring_notes {
        let note = find_ring(chart, id)?;
        let mut changed = note.clone();
        let length = Span::Beats(beats);
        changed.kind = match (&note.kind, is_long) {
            (RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. }, true) => RingNoteKind::Hold {
                key: *key,
                duration: length,
            },
            (RingNoteKind::Hold { key, .. }, false) => RingNoteKind::Tap {
                key: *key,
                style: TapStyle::default(),
            },
            (RingNoteKind::Touch { area, firework } | RingNoteKind::TouchHold { area, firework, .. }, true) => {
                RingNoteKind::TouchHold {
                    area: *area,
                    duration: length,
                    firework: *firework,
                }
            }
            (RingNoteKind::TouchHold { area, firework, .. }, false) => RingNoteKind::Touch {
                area: *area,
                firework: *firework,
            },
            (kind, _) => kind.clone(),
        };
        if changed != *note {
            edits.push(Edit::UpdateRingNote {
                chart: chart.id.clone(),
                note: changed,
            });
        }
    }
    for &id in &selection.line_notes {
        let note = find_line(chart, id)?;
        let mut changed = note.clone();
        changed.end_beat = note.beat.checked_add(beats)?;
        if is_long {
            changed.kind = LineNoteKind::Hold;
        } else if note.kind == LineNoteKind::Hold {
            changed.kind = LineNoteKind::Tap;
        }
        if changed != *note {
            edits.push(Edit::UpdateLineNote {
                chart: chart.id.clone(),
                note: changed,
            });
        }
    }
    Ok(edits)
}

/// The edits that change the numbers of the selected line notes of `chart` by `how`, as the module describes. Ring
/// notes and lines are left alone. Only notes that change become edits.
///
/// # Errors
///
/// [`PropertyError::Invalid`] for an amount or factor that is not finite, an opacity beyond -255 to 255, or a
/// negative width or judgment width factor, and [`PropertyError::LineNoteNotFound`] for a selected line note the
/// chart does not have.
pub fn adjust(chart: &Chart, selection: &Selection, how: &Adjust) -> Result<Vec<Edit>, PropertyError> {
    let numbers = [
        (
            "add.position_x",
            how.add.position_x,
            f64::NEG_INFINITY,
            f64::INFINITY,
            "a finite number",
        ),
        (
            "add.y_offset",
            how.add.y_offset,
            f64::NEG_INFINITY,
            f64::INFINITY,
            "a finite number",
        ),
        ("add.alpha", how.add.alpha, -255.0, 255.0, "from -255 to 255"),
        (
            "add.visible_time",
            how.add.visible_time,
            f64::NEG_INFINITY,
            f64::INFINITY,
            "a finite number",
        ),
        (
            "multiply.speed",
            how.multiply.speed,
            f64::NEG_INFINITY,
            f64::INFINITY,
            "a finite number",
        ),
        (
            "multiply.size",
            how.multiply.size,
            0.0,
            f64::INFINITY,
            "a finite number of 0 or more",
        ),
        (
            "multiply.judge_area",
            how.multiply.judge_area,
            0.0,
            f64::INFINITY,
            "a finite number of 0 or more",
        ),
    ];
    for (property, value, least, most, allowed) in numbers {
        let Some(value) = value else { continue };
        if !value.is_finite() || value < least || value > most {
            return Err(PropertyError::Invalid {
                property,
                value,
                allowed,
            });
        }
    }
    let mut edits = Vec::new();
    for &id in &selection.line_notes {
        let note = find_line(chart, id)?;
        let mut changed = note.clone();
        let add = |value: &mut f64, amount: Option<f64>| *value += amount.unwrap_or(0.0);
        let times = |value: &mut f64, factor: Option<f64>| *value *= factor.unwrap_or(1.0);
        add(&mut changed.position_x, how.add.position_x);
        add(&mut changed.y_offset, how.add.y_offset);
        // Only a number asked to change is kept in range, so a note's own out-of-range value is left alone.
        if how.add.alpha.is_some() {
            add(&mut changed.alpha, how.add.alpha);
            changed.alpha = changed.alpha.clamp(0.0, 255.0);
        }
        if how.add.visible_time.is_some() {
            add(&mut changed.visible_time, how.add.visible_time);
            changed.visible_time = changed.visible_time.max(0.0);
        }
        times(&mut changed.speed, how.multiply.speed);
        times(&mut changed.size, how.multiply.size);
        times(&mut changed.judge_area, how.multiply.judge_area);
        if changed != *note {
            edits.push(Edit::UpdateLineNote {
                chart: chart.id.clone(),
                note: changed,
            });
        }
    }
    Ok(edits)
}

fn find_ring(chart: &Chart, id: ObjectId) -> Result<&RingNote, PropertyError> {
    chart
        .ring
        .iter()
        .flat_map(|ring| &ring.notes)
        .find(|note| note.id == id)
        .ok_or(PropertyError::RingNoteNotFound(id))
}

fn find_line(chart: &Chart, id: ObjectId) -> Result<&LineNote, PropertyError> {
    chart
        .lines
        .iter()
        .flat_map(|playfield| &playfield.lines)
        .flat_map(|line| &line.notes)
        .find(|note| note.id == id)
        .ok_or(PropertyError::LineNoteNotFound(id))
}

fn check(line: &LineChange) -> Result<(), PropertyError> {
    let numbers = [
        ("position_x", line.position_x, f64::NEG_INFINITY, "a finite number"),
        ("speed", line.speed, f64::NEG_INFINITY, "a finite number"),
        ("y_offset", line.y_offset, f64::NEG_INFINITY, "a finite number"),
        ("size", line.size, 0.0, "a finite number of 0 or more"),
        ("judge_area", line.judge_area, 0.0, "a finite number of 0 or more"),
        ("visible_time", line.visible_time, 0.0, "a finite number of 0 or more"),
        ("alpha", line.alpha, 0.0, "from 0 to 255"),
    ];
    for (property, value, least, allowed) in numbers {
        let Some(value) = value else { continue };
        let most = if property == "alpha" { 255.0 } else { f64::INFINITY };
        if !value.is_finite() || value < least || value > most {
            return Err(PropertyError::Invalid {
                property,
                value,
                allowed,
            });
        }
    }
    Ok(())
}

fn set_ring(note: &mut RingNote, what: &RingChange) {
    let modifiers = &mut note.modifiers;
    for (flag, value) in [
        (&mut modifiers.is_break, what.is_break),
        (&mut modifiers.is_ex, what.is_ex),
        (&mut modifiers.is_mine, what.is_mine),
    ] {
        if let Some(value) = value {
            *flag = value;
        }
    }
    match &mut note.kind {
        RingNoteKind::Tap { style, .. } => {
            if let Some(tap_style) = what.tap_style {
                *style = tap_style;
            }
        }
        RingNoteKind::Touch { firework, .. } | RingNoteKind::TouchHold { firework, .. } => {
            if let Some(value) = what.firework {
                *firework = value;
            }
        }
        RingNoteKind::Slide { tracks, .. } => {
            if let Some(value) = what.slide_break {
                for track in tracks {
                    track.modifiers.is_break = value;
                }
            }
        }
        RingNoteKind::Hold { .. } | RingNoteKind::Raw { .. } => {}
    }
}

fn set_line(note: &mut LineNote, what: &LineChange) -> Result<(), PropertyError> {
    if let Some(kind) = what.kind {
        if kind == LineNoteKind::Hold && note.end_beat <= note.beat {
            return Err(PropertyError::NoLength(note.id));
        }
        if kind != LineNoteKind::Hold {
            note.end_beat = note.beat;
        }
        note.kind = kind;
    }
    if let Some(side) = what.side {
        note.side = side;
    }
    if let Some(is_fake) = what.is_fake {
        note.is_fake = is_fake;
    }
    for (field, value) in [
        (&mut note.position_x, what.position_x),
        (&mut note.speed, what.speed),
        (&mut note.size, what.size),
        (&mut note.judge_area, what.judge_area),
        (&mut note.y_offset, what.y_offset),
        (&mut note.visible_time, what.visible_time),
        (&mut note.alpha, what.alpha),
    ] {
        if let Some(value) = value {
            *field = value;
        }
    }
    if let Some(hitsound) = &what.hitsound {
        note.hitsound.clone_from(hitsound);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
