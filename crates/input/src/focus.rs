//! Keyboard and gamepad focus navigation (D165), for VISION's interface accessibility: every control can be reached
//! with the arrow keys, a gamepad's direction pad or Tab alone.
//!
//! [`step`] moves the focus from one control to the nearest in a direction, the way the `FocusUp`, `FocusDown`,
//! `FocusLeft` and `FocusRight` commands of [`crate::shortcuts`] need it. [`tab_order`] lists the controls in reading
//! order, row by row and left to right, for Tab and for a screen reader that walks the screen. Disabled controls are
//! skipped by both.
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
        }
    }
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

/// How far ahead `to` is of `from` in `direction`, and how far off to the side, or `None` if it is not ahead:
/// ahead means its center lies past the center of `from`, and the near edge of `to` is not behind the far edge of
/// `from` by more than half its size, so overlapping controls still count.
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
    fn controls_read_from_json() {
        let control: Control =
            serde_json::from_str(r#"{"id": "play", "rect": {"x": 0, "y": 0, "width": 10, "height": 10}}"#).unwrap();
        assert!(control.is_enabled);
        assert_eq!(serde_json::to_string(&Direction::Left).unwrap(), r#""left""#);
    }
}
