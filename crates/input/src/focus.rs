//! Keyboard and gamepad focus navigation (D165), for VISION's interface accessibility: every control can be reached
//! with the arrow keys, a gamepad's direction pad or Tab alone.
//!
//! [`step`] moves the focus from one control to the nearest in a direction, the way the `FocusUp`, `FocusDown`,
//! `FocusLeft` and `FocusRight` commands of [`crate::shortcuts`] need it. [`tab_order`] lists the controls in reading
//! order, row by row and left to right, for Tab and for a screen reader that walks the screen. Disabled controls are
//! skipped by both. [`check`] finds what a screen reader or a finger would trip on (D166): a control without a role
//! or a label, an ID used twice, or a target too small to tap.
//!
//! ```
//! use urg_input::focus::{step, tab_order, Control, Direction, Rect};
//!
//! let control = |id: &str, x, y| Control::new(id, Rect { x, y, width: 100.0, height: 40.0 });
//! let controls = [control("play", 0.0, 0.0), control("edit", 120.0, 0.0), control("settings", 0.0, 60.0)];
//! assert_eq!(step(&controls, "play", Direction::Right), Some("edit"));
//! assert_eq!(step(&controls, "edit", Direction::Down), Some("settings"));
//! assert_eq!(step(&controls, "play", Direction::Up), None);
//! assert_eq!(tab_order(&controls), ["play", "edit", "settings"]);
//! ```

use serde::{Deserialize, Serialize};

/// A control's place on the screen, in any unit with `y` growing downwards.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// The width.
    pub width: f64,
    /// The height.
    pub height: f64,
}

impl Rect {
    fn right(&self) -> f64 {
        self.x + self.width
    }

    fn bottom(&self) -> f64 {
        self.y + self.height
    }

    fn center(&self) -> (f64, f64) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }
}

/// What kind of control it is, for a screen reader to announce (D166).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Role {
    /// A button.
    Button,
    /// A switch that is on or off.
    Toggle,
    /// A slider or a stepper for a number.
    Slider,
    /// A text field.
    TextField,
    /// A link to another screen.
    Link,
    /// A tab of a tab bar.
    Tab,
    /// An item of a menu.
    MenuItem,
    /// An item of a list, such as a song.
    ListItem,
}

/// The smallest width and height of a control in CSS pixels that a finger can tap reliably, WCAG 2.2's minimum
/// target size.
pub const MIN_TARGET_SIZE: f64 = 24.0;

/// A control that can take the focus.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Control {
    /// The control's ID, unique on the screen.
    pub id: String,
    /// Where it is.
    pub rect: Rect,
    /// Whether it can take the focus now.
    #[serde(default = "enabled")]
    pub is_enabled: bool,
    /// What kind of control it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<Role>,
    /// What a screen reader reads for it, in the interface language, such as "Play" for a button that shows only a
    /// triangle.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

const fn enabled() -> bool {
    true
}

impl Control {
    /// An enabled control.
    pub fn new(id: impl Into<String>, rect: Rect) -> Self {
        Self {
            id: id.into(),
            rect,
            is_enabled: true,
            role: None,
            label: None,
        }
    }

    /// The control with a role and a label.
    pub fn labeled(mut self, role: Role, label: impl Into<String>) -> Self {
        self.role = Some(role);
        self.label = Some(label.into());
        self
    }
}

/// Something about a control that a screen reader or a finger would trip on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "problem")]
pub enum Problem {
    /// Two controls on the screen share an ID, so the focus cannot tell them apart.
    DuplicateId {
        /// The ID.
        id: String,
    },
    /// A control has no role, so a screen reader cannot say what it is.
    NoRole {
        /// The control.
        id: String,
    },
    /// A control has no label, or only white space, so a screen reader has nothing to read.
    NoLabel {
        /// The control.
        id: String,
    },
    /// A control is narrower or lower than [`MIN_TARGET_SIZE`].
    TooSmall {
        /// The control.
        id: String,
    },
}

/// What a screen reader or a finger would trip on among `controls`, with sizes in CSS pixels, in the order of the
/// controls. Disabled controls are checked too, since a screen reader still reads them.
pub fn check(controls: &[Control]) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    for control in controls {
        let id = || control.id.clone();
        if !seen.insert(control.id.as_str()) {
            problems.push(Problem::DuplicateId { id: id() });
        }
        if control.role.is_none() {
            problems.push(Problem::NoRole { id: id() });
        }
        if control.label.as_deref().is_none_or(|label| label.trim().is_empty()) {
            problems.push(Problem::NoLabel { id: id() });
        }
        if control
            .rect
            .width
            .min(control.rect.height)
            .total_cmp(&MIN_TARGET_SIZE)
            .is_lt()
        {
            problems.push(Problem::TooSmall { id: id() });
        }
    }
    problems
}

/// A direction to move the focus in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Direction {
    /// Up.
    Up,
    /// Down.
    Down,
    /// Left.
    Left,
    /// Right.
    Right,
}

/// How far ahead `to` is of `from` in `direction`, how far off to the side and whether the two are in line, or
/// `None` if it is not ahead. Ahead means its center lies past the center of `from`, so overlapping controls still
/// count; the distance ahead is the gap between their facing edges, 0 when they overlap.
fn offsets(from: &Rect, to: &Rect, direction: Direction) -> Option<(f64, f64, bool)> {
    let ((from_x, from_y), (to_x, to_y)) = (from.center(), to.center());
    let (ahead, gap, side, overlaps) = match direction {
        Direction::Right => (
            to_x - from_x,
            to.x - from.right(),
            to_y - from_y,
            from.y < to.bottom() && to.y < from.bottom(),
        ),
        Direction::Left => (
            from_x - to_x,
            from.x - to.right(),
            to_y - from_y,
            from.y < to.bottom() && to.y < from.bottom(),
        ),
        Direction::Down => (
            to_y - from_y,
            to.y - from.bottom(),
            to_x - from_x,
            from.x < to.right() && to.x < from.right(),
        ),
        Direction::Up => (
            from_y - to_y,
            from.y - to.bottom(),
            to_x - from_x,
            from.x < to.right() && to.x < from.right(),
        ),
    };
    (ahead > 0.0).then_some((gap.max(0.0), side.abs(), overlaps))
}

/// The control the focus moves to from the control `current` in `direction`: among the enabled controls ahead,
/// those in line with it come first, then the one with the smallest distance ahead plus twice the distance to the
/// side, so the focus keeps to the row or column it is in. `None` at the edge of the screen or for an unknown
/// `current`; the host may then wrap around or leave the focus where it is.
pub fn step<'a>(controls: &'a [Control], current: &str, direction: Direction) -> Option<&'a str> {
    let from = controls.iter().find(|control| control.id == current)?;
    controls
        .iter()
        .filter(|control| control.is_enabled && control.id != current)
        .filter_map(|control| {
            offsets(&from.rect, &control.rect, direction)
                .map(|(gap, side, overlaps)| (!overlaps, gap + 2.0 * side, control))
        })
        .min_by(|a, b| a.0.cmp(&b.0).then(a.1.total_cmp(&b.1)))
        .map(|(_, _, control)| control.id.as_str())
}

/// The enabled controls in reading order: rows from top to bottom, each left to right. A control joins the row of
/// the control above it when they overlap by at least half the height of the shorter one.
pub fn tab_order(controls: &[Control]) -> Vec<&str> {
    let mut enabled: Vec<&Control> = controls.iter().filter(|control| control.is_enabled).collect();
    enabled.sort_by(|a, b| a.rect.y.total_cmp(&b.rect.y).then(a.rect.x.total_cmp(&b.rect.x)));
    let mut rows: Vec<Vec<&Control>> = Vec::new();
    for control in enabled {
        let joins = rows.last().is_some_and(|row| {
            let first = &row[0].rect;
            let overlap = first.bottom().min(control.rect.bottom()) - first.y.max(control.rect.y);
            overlap >= first.height.min(control.rect.height) / 2.0
        });
        match rows.last_mut() {
            Some(row) if joins => row.push(control),
            _ => rows.push(vec![control]),
        }
    }
    rows.into_iter()
        .flat_map(|mut row| {
            row.sort_by(|a, b| a.rect.x.total_cmp(&b.rect.x));
            row
        })
        .map(|control| control.id.as_str())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn control(id: &str, x: f64, y: f64, width: f64, height: f64) -> Control {
        Control::new(id, Rect { x, y, width, height })
    }

    /// A song list on the left and two buttons on the right, the lower one wide.
    fn screen() -> Vec<Control> {
        vec![
            control("song1", 0.0, 0.0, 200.0, 50.0),
            control("song2", 0.0, 60.0, 200.0, 50.0),
            control("song3", 0.0, 120.0, 200.0, 50.0),
            control("play", 300.0, 100.0, 100.0, 50.0),
            control("options", 260.0, 200.0, 200.0, 50.0),
        ]
    }

    #[test]
    fn the_focus_moves_to_the_nearest_control_in_line() {
        let controls = screen();
        assert_eq!(step(&controls, "song1", Direction::Down), Some("song2"));
        assert_eq!(step(&controls, "song3", Direction::Up), Some("song2"));
        assert_eq!(step(&controls, "song3", Direction::Right), Some("play"));
        assert_eq!(step(&controls, "song1", Direction::Right), Some("play"));
        assert_eq!(step(&controls, "play", Direction::Left), Some("song3"));
        assert_eq!(step(&controls, "play", Direction::Down), Some("options"));
        assert_eq!(step(&controls, "options", Direction::Up), Some("play"));
        assert_eq!(step(&controls, "song1", Direction::Up), None);
        assert_eq!(step(&controls, "options", Direction::Right), None);
        assert_eq!(step(&controls, "missing", Direction::Down), None);
    }

    #[test]
    fn disabled_controls_are_skipped() {
        let mut controls = screen();
        controls[1].is_enabled = false;
        assert_eq!(step(&controls, "song1", Direction::Down), Some("song3"));
        assert!(!tab_order(&controls).contains(&"song2"));
    }

    #[test]
    fn tab_order_reads_row_by_row() {
        let controls = [
            control("search", 0.0, 0.0, 300.0, 40.0),
            control("sort", 320.0, 5.0, 80.0, 30.0),
            control("a", 200.0, 60.0, 100.0, 100.0),
            control("b", 0.0, 70.0, 100.0, 100.0),
            control("c", 0.0, 200.0, 100.0, 100.0),
        ];
        assert_eq!(tab_order(&controls), ["search", "sort", "b", "a", "c"]);
    }

    #[test]
    fn unlabeled_duplicate_and_tiny_controls_are_found() {
        let controls = [
            control("play", 0.0, 0.0, 100.0, 40.0).labeled(Role::Button, "Play"),
            control("play", 0.0, 60.0, 100.0, 40.0).labeled(Role::Button, "Play again"),
            control("close", 200.0, 0.0, 16.0, 16.0).labeled(Role::Button, " "),
            control("volume", 0.0, 120.0, 200.0, 30.0),
        ];
        let id = |id: &str| id.to_owned();
        assert_eq!(
            check(&controls),
            [
                Problem::DuplicateId { id: id("play") },
                Problem::NoLabel { id: id("close") },
                Problem::TooSmall { id: id("close") },
                Problem::NoRole { id: id("volume") },
                Problem::NoLabel { id: id("volume") },
            ]
        );
        assert_eq!(check(&controls[..1]), []);
    }

    #[test]
    fn controls_read_from_json() {
        let control: Control =
            serde_json::from_str(r#"{"id": "play", "rect": {"x": 0, "y": 0, "width": 10, "height": 10}}"#).unwrap();
        assert!(control.is_enabled && control.role.is_none());
        let control: Control = serde_json::from_str(
            r#"{"id": "a", "rect": {"x": 0, "y": 0, "width": 10, "height": 10}, "role": "list_item", "label": "Song"}"#,
        )
        .unwrap();
        assert_eq!(
            (control.role, control.label.as_deref()),
            (Some(Role::ListItem), Some("Song"))
        );
        assert_eq!(serde_json::to_string(&Direction::Left).unwrap(), r#""left""#);
    }
}
