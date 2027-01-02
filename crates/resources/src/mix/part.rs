//! Keep the player's editable pieces separate from URS and the public conversion API.

use serde::{Deserialize, Serialize};

use crate::conversion::Part as Standard;
use crate::skin::Component;

/// One play-skin part. Includes optional image layers absent from the URS 1 format.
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
    /// Band 1 of a fan Slide, counting from its starting key.
    Fan01,
    /// Band 2 of a fan Slide, counting from its starting key.
    Fan02,
    /// Band 3 of a fan Slide, counting from its starting key.
    Fan03,
    /// Band 4 of a fan Slide, counting from its starting key.
    Fan04,
    /// Band 5 of a fan Slide, counting from its starting key.
    Fan05,
    /// Band 6 of a fan Slide, counting from its starting key.
    Fan06,
    /// Band 7 of a fan Slide, counting from its starting key.
    Fan07,
    /// Band 8 of a fan Slide, counting from its starting key.
    Fan08,
    /// Band 9 of a fan Slide, counting from its starting key.
    Fan09,
    /// Band 10 of a fan Slide, counting from its starting key.
    Fan10,
    /// Band 11 of a fan Slide, counting from its starting key.
    Fan11,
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
    /// Outline for the second Touch in one area.
    TouchSecond,
    /// Outline for the third Touch in one area.
    TouchThird,
    /// Indicator for the instant an unplayed Touch arrives.
    TouchArrival,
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
    /// Phira's independent Perfect and Good colors, even without a hit animation.
    LineColor,
    /// The judgement text.
    JudgementText,
    /// A Break award of 2600 points.
    Break2600,
    /// A Break award of 2550 points.
    Break2550,
    /// A Break award of 2500 points.
    Break2500,
    /// A Break award of 2000 points.
    Break2000,
    /// A Break award of 1500 points.
    Break1500,
    /// A Break award of 1250 points.
    Break1250,
    /// A Break award of 1000 points.
    Break1000,
    /// A Break award of 0 points.
    Break0,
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
    /// Break point labels supplied by a MajdataPlay skin, independent of the scoring rules.
    pub const BREAK_SCORES: [(u64, Self); 8] = [
        (2600, Self::Break2600),
        (2550, Self::Break2550),
        (2500, Self::Break2500),
        (2000, Self::Break2000),
        (1500, Self::Break1500),
        (1250, Self::Break1250),
        (1000, Self::Break1000),
        (0, Self::Break0),
    ];

    /// The optional fan Slide bands from the narrow end toward the three finishing keys.
    pub const FAN_BANDS: [Self; 11] = [
        Self::Fan01,
        Self::Fan02,
        Self::Fan03,
        Self::Fan04,
        Self::Fan05,
        Self::Fan06,
        Self::Fan07,
        Self::Fan08,
        Self::Fan09,
        Self::Fan10,
        Self::Fan11,
    ];

    /// The two outlines behind the front Touch, from inside to outside.
    pub const TOUCH_LAYERS: [Self; 2] = [Self::TouchSecond, Self::TouchThird];

    /// The optional Touch Hold sprites, clockwise from the top in the URG playfield.
    pub const TOUCH_HOLD_CORNERS: [Self; 4] = [
        Self::TouchHoldTop,
        Self::TouchHoldRight,
        Self::TouchHoldBottom,
        Self::TouchHoldLeft,
    ];

    /// Every optional layer belongs to a single group in the play-skin mixer.
    pub fn component(self) -> Component {
        match self.standard() {
            Some(part) => part.component(),
            None if self == Self::LineColor => Component::JudgementAreas,
            None if self.is_fan_band() => Component::Tracks,
            None if Self::BREAK_SCORES.iter().any(|&(_, part)| part == self) => Component::JudgementText,
            None => Component::Notes,
        }
    }

    /// Whether this is an individual fan band.
    pub fn is_fan_band(self) -> bool {
        Self::FAN_BANDS.contains(&self)
    }

    /// Only sound parts may supply audio.
    pub fn is_sound(self) -> bool {
        self.standard().is_some_and(Standard::is_sound)
    }
}

// Keep the two mappings inverse. Adding a standard part requires updating this list
// because the match on Standard is exhaustive. A mixer-only layer never becomes a
// legal pack.json key through a player update.
macro_rules! standard_parts {
    ($($name:ident),+ $(,)?) => {
        impl From<Standard> for Part {
            fn from(part: Standard) -> Self {
                match part {
                    $(Standard::$name => Self::$name,)+
                }
            }
        }

        impl Part {
            /// Corresponding conversion and URS 1 part, if the format defines one.
            pub const fn standard(self) -> Option<Standard> {
                match self {
                    $(Self::$name => Some(Standard::$name),)+
                    _ => None,
                }
            }
        }
    };
}

standard_parts! {
    Tap, Hold, Slide, SlidePath, Touch, Drag, Flick, Break, Simultaneous,
    Ring, JudgementLine, JudgementText, HitEffect, TapSound, DragSound, FlickSound,
}
