//! Converting a skin to another playfield or format (D199), as VISION's cross-format skin conversion describes it:
//! match the parts a skin has with the parts the target needs, let the player change the matches, report what was
//! converted, what the default skin fills in and what is left over, and lay out frame sequences as sprite sheets or
//! back.
//!
//! The parts are finer than the [`Component`]s a preset mixes, because a target may need a Slide image where the
//! source only has Tap and Hold images. Filling a missing part from the default skin is only for converting skins;
//! opening a chart still skips missing resources part by part.
//!
//! ```
//! use std::collections::{BTreeMap, BTreeSet};
//! use urg_resources::conversion::{Fill, Part, Playfield, convert};
//! use urg_resources::phira;
//!
//! let source = phira::parts(["click.png", "hold.png", "hit_fx.png", "click.ogg"]);
//! let mut choices = BTreeMap::new();
//! // Use the Tap image for Touch notes too.
//! choices.insert(Part::Touch, Fill::From(Part::Tap));
//! let report = convert(&source, Playfield::Ring, &choices);
//! assert!(report.converted.contains(&Part::Hold));
//! assert_eq!(report.filled[&Part::Touch], Fill::From(Part::Tap));
//! assert_eq!(report.filled[&Part::Slide], Fill::Default);
//! ```

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::skin::Component;

#[cfg(test)]
mod tests;

/// The most frames a sprite sheet may hold.
pub const MAX_FRAMES: u32 = 1024;

/// One thing a skin draws or plays.
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// The Tap note.
    Tap,
    /// The Hold note.
    Hold,
    /// The Slide's star, the note the player touches first.
    Slide,
    /// The arrows or texture along a Slide's path.
    SlidePath,
    /// The Touch note.
    Touch,
    /// The center shared by a Touch and Touch Hold.
    TouchPoint,
    /// A Touch Hold's top corner, sourced from its upper-right quadrant.
    TouchHoldTop,
    /// A Touch Hold's right corner, sourced from its lower-right quadrant.
    TouchHoldRight,
    /// A Touch Hold's bottom corner, sourced from its lower-left quadrant.
    TouchHoldBottom,
    /// A Touch Hold's left corner, sourced from its upper-left quadrant.
    TouchHoldLeft,
    /// The background under a Touch Hold's progress arc.
    TouchHoldBorder,
    /// The Drag note.
    Drag,
    /// The Flick note.
    Flick,
    /// The Break note.
    Break,
    /// The look of notes that share their time with another note.
    Simultaneous,
    /// The ring and its buttons.
    Ring,
    /// The judgement line.
    JudgementLine,
    /// The judgement text.
    JudgementText,
    /// The effect when a note is hit.
    HitEffect,
    /// The sound of a hit, as for Tap, Hold, Slide and Touch notes.
    TapSound,
    /// The sound of a Drag note.
    DragSound,
    /// The sound of a Flick note.
    FlickSound,
}

impl Part {
    /// The optional Touch Hold sprites, clockwise from the top in the URG playfield.
    pub const TOUCH_HOLD_CORNERS: [Self; 4] = [
        Self::TouchHoldTop,
        Self::TouchHoldRight,
        Self::TouchHoldBottom,
        Self::TouchHoldLeft,
    ];

    /// The preset component the part belongs to.
    pub const fn component(self) -> Component {
        match self {
            Self::Tap
            | Self::Hold
            | Self::Slide
            | Self::Touch
            | Self::TouchPoint
            | Self::TouchHoldTop
            | Self::TouchHoldRight
            | Self::TouchHoldBottom
            | Self::TouchHoldLeft
            | Self::TouchHoldBorder
            | Self::Drag
            | Self::Flick => Component::Notes,
            Self::Break | Self::Simultaneous => Component::SpecialNotes,
            Self::SlidePath => Component::Tracks,
            Self::Ring | Self::JudgementLine => Component::JudgementAreas,
            Self::JudgementText => Component::JudgementText,
            Self::HitEffect => Component::Effects,
            Self::TapSound | Self::DragSound | Self::FlickSound => Component::HitSounds,
        }
    }

    /// Whether the part is a sound, which only another sound can stand in for.
    pub const fn is_sound(self) -> bool {
        matches!(self, Self::TapSound | Self::DragSound | Self::FlickSound)
    }
}

/// A playfield a skin is converted for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Playfield {
    /// The ring playfield.
    Ring,
    /// The falling playfield, where notes fall onto judgement lines.
    Falling,
}

impl Playfield {
    /// The parts a skin for the playfield needs.
    pub const fn needs(self) -> &'static [Part] {
        match self {
            Self::Ring => &[
                Part::Tap,
                Part::Hold,
                Part::Slide,
                Part::SlidePath,
                Part::Touch,
                Part::Break,
                Part::Simultaneous,
                Part::Ring,
                Part::JudgementText,
                Part::HitEffect,
                Part::TapSound,
            ],
            Self::Falling => &[
                Part::Tap,
                Part::Hold,
                Part::Drag,
                Part::Flick,
                Part::Simultaneous,
                Part::JudgementLine,
                Part::HitEffect,
                Part::TapSound,
                Part::DragSound,
                Part::FlickSound,
            ],
        }
    }
}

/// Where a needed part comes from when the source skin does not have it, or when the player picks another.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "part")]
pub enum Fill {
    /// Another part of the source skin, such as the Tap image for Touch notes.
    From(Part),
    /// The default skin.
    Default,
    /// Nothing, so the converted skin has no such part and charts fall back to the default skin when they play.
    Leave,
}

/// A player's choice that cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Problem {
    /// The choice is for a part the target does not need.
    NotNeeded {
        /// The part.
        part: Part,
    },
    /// The choice takes a part the source skin does not have.
    NotInSource {
        /// The part chosen for.
        part: Part,
        /// The part it takes.
        from: Part,
    },
    /// The choice puts a sound in place of an image or an image in place of a sound.
    WrongKind {
        /// The part chosen for.
        part: Part,
        /// The part it takes.
        from: Part,
    },
}

/// What converting a skin comes to, for the compatibility report shown before export.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Report {
    /// Needed parts taken from the same part of the source.
    pub converted: BTreeSet<Part>,
    /// Needed parts taken from elsewhere: another part of the source, the default skin or nothing.
    pub filled: BTreeMap<Part, Fill>,
    /// Parts of the source the target has no use for and no choice takes.
    pub unused: BTreeSet<Part>,
    /// Choices that were set aside, with the automatic match used instead.
    pub problems: Vec<Problem>,
}

impl Report {
    /// Whether every needed part comes from the source skin.
    pub fn is_complete(&self) -> bool {
        self.filled.values().all(|fill| matches!(fill, Fill::From(_)))
    }
}

/// Matches the parts `source` has with the parts `target` needs. Each needed part comes from the same part of the
/// source when it has one, and otherwise from the default skin, unless `choices` says otherwise. Choices that cannot
/// be used are reported and left out.
pub fn convert(source: &BTreeSet<Part>, target: Playfield, choices: &BTreeMap<Part, Fill>) -> Report {
    let needs = target.needs();
    let mut report = Report::default();
    for (&part, &fill) in choices {
        let problem = if !needs.contains(&part) {
            Some(Problem::NotNeeded { part })
        } else if let Fill::From(from) = fill {
            if !source.contains(&from) {
                Some(Problem::NotInSource { part, from })
            } else if from.is_sound() != part.is_sound() {
                Some(Problem::WrongKind { part, from })
            } else {
                None
            }
        } else {
            None
        };
        report.problems.extend(problem);
    }
    let rejected: BTreeSet<Part> = report
        .problems
        .iter()
        .map(|problem| match *problem {
            Problem::NotNeeded { part } | Problem::NotInSource { part, .. } | Problem::WrongKind { part, .. } => part,
        })
        .collect();
    let mut used = BTreeSet::new();
    for &part in needs {
        let fill = choices
            .get(&part)
            .filter(|_| !rejected.contains(&part))
            .copied()
            .unwrap_or(if source.contains(&part) {
                Fill::From(part)
            } else {
                Fill::Default
            });
        match fill {
            Fill::From(from) if from == part => {
                report.converted.insert(part);
            }
            other => {
                report.filled.insert(part, other);
            }
        }
        if let Fill::From(from) = fill {
            used.insert(from);
        }
    }
    report.unused = source.difference(&used).copied().collect();
    report
}

/// How frames are laid out in a sprite sheet: left to right, then top to bottom.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Sheet {
    /// Frames per row.
    pub columns: u32,
    /// Rows.
    pub rows: u32,
    /// The size of one frame in pixels, as width and height.
    pub frame: (u32, u32),
}

/// Where one frame sits in a sprite sheet, in pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cell {
    /// The left edge.
    pub x: u32,
    /// The top edge.
    pub y: u32,
    /// The width.
    pub width: u32,
    /// The height.
    pub height: u32,
}

impl Sheet {
    /// A sheet for `count` frames of `frame` pixels, as square as `max_width` pixels allow, or `None` when there
    /// are no frames, more than [`MAX_FRAMES`], a frame has no size or is wider than `max_width`, or the sheet would be
    /// taller than `u32::MAX` pixels.
    pub fn pack(count: u32, frame: (u32, u32), max_width: u32) -> Option<Self> {
        if count == 0 || count > MAX_FRAMES || frame.0 == 0 || frame.1 == 0 || frame.0 > max_width {
            return None;
        }
        // The smallest number of columns that makes the sheet at least as wide as it is tall, counted in 64 bits
        // so that large frames cannot wrap around.
        let (width, height) = (u64::from(frame.0), u64::from(frame.1));
        let square = (1..=count)
            .find(|&columns| u64::from(columns) * width >= u64::from(count.div_ceil(columns)) * height)
            .unwrap_or(count);
        let columns = square.min(max_width / frame.0).max(1);
        let rows = count.div_ceil(columns);
        // A sheet taller than a `u32` can count has no size to give.
        rows.checked_mul(frame.1)?;
        Some(Self { columns, rows, frame })
    }

    /// The sheet that cuts an image of `size` pixels into `columns` by `rows` frames, as Phira's hit effect is cut,
    /// or `None` when the grid is empty or does not divide the image evenly.
    pub fn cut(size: (u32, u32), columns: u32, rows: u32) -> Option<Self> {
        if columns == 0 || rows == 0 || !size.0.is_multiple_of(columns) || !size.1.is_multiple_of(rows) {
            return None;
        }
        let frame = (size.0 / columns, size.1 / rows);
        (frame.0 > 0 && frame.1 > 0).then_some(Self { columns, rows, frame })
    }

    /// The size of the whole sheet in pixels.
    pub const fn size(&self) -> (u32, u32) {
        (self.columns * self.frame.0, self.rows * self.frame.1)
    }

    /// Where frame `index` sits, or `None` past the last cell.
    pub fn cell(&self, index: u32) -> Option<Cell> {
        (index < self.columns * self.rows).then(|| Cell {
            x: index % self.columns * self.frame.0,
            y: index / self.columns * self.frame.1,
            width: self.frame.0,
            height: self.frame.1,
        })
    }
}
