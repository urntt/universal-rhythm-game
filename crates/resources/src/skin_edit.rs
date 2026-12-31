//! Edits for the built-in skin editor (D209), as VISION's built-in skin editor describes it.
//!
//! The editor works on a copy of a `.urs` [`Description`]: each [`Edit`] replaces how one part looks or sounds,
//! where one widget goes, the theme or the pack's details, and [`Session`] keeps them so they can be undone and
//! redone. Dragging a widget is turned into a [`Placement`] by [`drop_at`], measured from the nearest of the nine
//! points of the screen, so the layout keeps its place on other screen shapes. Image and sound files themselves
//! are the host's; an edit only names their paths in the pack.
//!
//! ```
//! use urg_resources::conversion::Part;
//! use urg_resources::skin_edit::{Edit, Session};
//! use urg_resources::urs::{Description, Look};
//!
//! let mut session = Session::new(Description::new("neon", "Neon"));
//! session.apply(Edit::Look { part: Part::Tap, look: Some(Look::image("tap.png")) });
//! assert!(session.description().parts.contains_key(&Part::Tap));
//! assert!(session.undo());
//! assert!(session.description().parts.is_empty());
//! assert!(session.redo());
//! ```

use serde::{Deserialize, Serialize};

use crate::conversion::Part;
use crate::theme::Theme;
use crate::urs::{Anchor, Description, Look, Placement, Widget};

/// The most edits a session keeps to undo.
pub const MAX_UNDO: usize = 500;

/// The pack's details, as the editor's details panel changes them.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Details {
    /// The name to show.
    pub name: String,
    /// Who made it.
    #[serde(default)]
    pub author: String,
    /// Its own version.
    #[serde(default)]
    pub version: String,
    /// Its licence.
    #[serde(default)]
    pub license: Option<String>,
}

/// One change to a pack.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Edit {
    /// How a part looks or sounds, or `None` to leave it to other packs.
    Look {
        /// The part.
        part: Part,
        /// Its new look.
        look: Option<Look>,
    },
    /// Where a widget goes, or `None` for the default place.
    Placement {
        /// The widget.
        widget: Widget,
        /// Its new place.
        placement: Option<Placement>,
    },
    /// The app theme, or `None` for a pack without one.
    Theme {
        /// The new theme.
        theme: Option<Theme>,
    },
    /// The pack's name, author, version and licence. The ID and where it came from stay.
    Details {
        /// The new details.
        details: Details,
    },
}

impl Edit {
    /// Makes the edit and returns the one that undoes it.
    pub fn apply_to(self, description: &mut Description) -> Edit {
        match self {
            Self::Look { part, look } => {
                let old = match look {
                    Some(look) => description.parts.insert(part, look),
                    None => description.parts.remove(&part),
                };
                Self::Look { part, look: old }
            }
            Self::Placement { widget, placement } => {
                let old = match placement {
                    Some(placement) => description.hud.insert(widget, placement),
                    None => description.hud.remove(&widget),
                };
                Self::Placement { widget, placement: old }
            }
            Self::Theme { theme } => Self::Theme {
                theme: std::mem::replace(&mut description.theme, theme),
            },
            Self::Details { details } => {
                let old = Details {
                    name: std::mem::replace(&mut description.name, details.name),
                    author: std::mem::replace(&mut description.author, details.author),
                    version: std::mem::replace(&mut description.version, details.version),
                    license: std::mem::replace(&mut description.license, details.license),
                };
                Self::Details { details: old }
            }
        }
    }
}

/// A pack being edited, with what can be undone and redone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Session {
    description: Description,
    undo: Vec<Edit>,
    redo: Vec<Edit>,
}

impl Session {
    /// Starts editing `description`.
    pub fn new(description: Description) -> Self {
        Self {
            description,
            undo: Vec::new(),
            redo: Vec::new(),
        }
    }

    /// The pack as it stands.
    pub fn description(&self) -> &Description {
        &self.description
    }

    /// The pack as it stands, ending the session.
    pub fn into_description(self) -> Description {
        self.description
    }

    /// Makes `edit`, which can then be undone; what was undone can no longer be redone. An edit that changes
    /// nothing is not kept.
    pub fn apply(&mut self, edit: Edit) {
        let inverse = edit.clone().apply_to(&mut self.description);
        if inverse == edit {
            return;
        }
        self.redo.clear();
        self.undo.push(inverse);
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    /// Undoes the last edit; false when there is none.
    pub fn undo(&mut self) -> bool {
        let Some(edit) = self.undo.pop() else {
            return false;
        };
        self.redo.push(edit.apply_to(&mut self.description));
        true
    }

    /// Redoes the last undone edit; false when there is none.
    pub fn redo(&mut self) -> bool {
        let Some(edit) = self.redo.pop() else {
            return false;
        };
        self.undo.push(edit.apply_to(&mut self.description));
        true
    }

    /// How many edits can be undone and redone.
    pub fn counts(&self) -> (usize, usize) {
        (self.undo.len(), self.redo.len())
    }
}

/// Where a widget dropped with its anchor point at `point`, on a screen `width` by `height`, goes: measured from
/// the nearest of the screen's nine points, with the offset kept within the screen and rounded to a thousandth of
/// the shorter side. Its scale and whether it is shown are kept from `placement`.
pub fn drop_at(placement: &Placement, point: [f64; 2], width: f64, height: f64) -> Placement {
    const ANCHORS: [Anchor; 9] = [
        Anchor::TopLeft,
        Anchor::Top,
        Anchor::TopRight,
        Anchor::Left,
        Anchor::Center,
        Anchor::Right,
        Anchor::BottomLeft,
        Anchor::Bottom,
        Anchor::BottomRight,
    ];
    // A screen with no size, or a size that is not a number, has only its corner; `clamp` would panic on it.
    let (width, height) = (width.max(0.0), height.max(0.0));
    let within = |value: f64, side: f64| if value.is_nan() { 0.0 } else { value.clamp(0.0, side) };
    let (x, y) = (within(point[0], width), within(point[1], height));
    let distance = |anchor: Anchor| {
        let [ax, ay] = anchor.point();
        (ax * width - x).hypot(ay * height - y)
    };
    let anchor = ANCHORS
        .into_iter()
        .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
        .unwrap_or_default();
    let [ax, ay] = anchor.point();
    let unit = width.min(height);
    let share = |value: f64| {
        if unit > 0.0 {
            ((value / unit).clamp(-1.0, 1.0) * 1000.0).round() / 1000.0
        } else {
            0.0
        }
    };
    Placement {
        anchor,
        offset: [share(x - ax * width), share(y - ay * height)],
        ..*placement
    }
}

#[cfg(test)]
mod tests;
