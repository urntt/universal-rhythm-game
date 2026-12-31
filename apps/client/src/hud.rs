//! Where the parts of the player's HUD go when the user moves them (D819): the song's title, the difficulty with the
//! view switch, the score, the combo and the status line. Both hosts keep the same placements and snap the same way.
//!
//! A placement is the point of the part named by [`Part::anchor`], as a fraction of the stage's panel, so it keeps
//! its place when the window changes size. A part without a placement stays where the host lays it out. Parts may go
//! anywhere on the panel, on the chart's canvas or beside it, and never past the panel's edges.
//!
//! ```
//! use urg_client::hud::{Box, HudLayout, Part, snap};
//!
//! let panel = Box::new(0.0, 0.0, 1000.0, 600.0);
//! let canvas = Box::new(200.0, 0.0, 600.0, 600.0);
//! // A score dragged to 5 pixels from the canvas's right edge snaps to it.
//! let moved = snap(Box::new(605.0, 40.0, 190.0, 60.0), &[], panel, canvas);
//! assert_eq!(moved.area.x, 610.0);
//! let mut layout = HudLayout::default();
//! layout.set(Part::Score, moved.area, panel);
//! assert_eq!(layout.place(Part::Score, [190.0, 60.0], panel), Some(moved.area));
//! ```

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// How close, in pixels, an edge or middle of a dragged part has to come to another for the part to snap to it.
pub const SNAP_DISTANCE: f64 = 8.0;

/// How far from the panel's edges the hosts lay out the HUD, in pixels; a part snaps to this margin as well.
pub const MARGIN: f64 = 24.0;

/// A part of the HUD that the user can move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Part {
    /// The cover, the song's title and its artist.
    Title,
    /// The difficulty and the switch between the views.
    Difficulty,
    /// The score or achievement, with its label.
    Score,
    /// The combo count, the word under it and the latest judgment.
    Combo,
    /// The automatic play mark, the tempo and the bar and beat.
    Status,
}

impl Part {
    /// Every part, in the order the hosts list them.
    pub const ALL: [Part; 5] = [Part::Title, Part::Difficulty, Part::Score, Part::Combo, Part::Status];

    /// The point of the part that a placement fixes, as a fraction of its width and height: the corner or middle
    /// that the host's own layout keeps still, so a part that grows, as a longer title or score does, grows the
    /// same way it does in place.
    pub const fn anchor(self) -> [f64; 2] {
        match self {
            Part::Title | Part::Difficulty => [0.0, 0.0],
            Part::Score => [1.0, 0.0],
            Part::Combo => [0.5, 0.5],
            Part::Status => [0.0, 1.0],
        }
    }

    /// The part's name in the saved layout.
    pub const fn key(self) -> &'static str {
        match self {
            Part::Title => "title",
            Part::Difficulty => "difficulty",
            Part::Score => "score",
            Part::Combo => "combo",
            Part::Status => "status",
        }
    }
}

/// A rectangle in the panel's pixels, with `y` down.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Box {
    /// The left edge.
    pub x: f64,
    /// The top edge.
    pub y: f64,
    /// The width.
    pub w: f64,
    /// The height.
    pub h: f64,
}

impl Box {
    /// A rectangle from its left, top, width and height.
    pub const fn new(x: f64, y: f64, w: f64, h: f64) -> Self {
        Self { x, y, w, h }
    }

    fn lines(self, axis: usize) -> [f64; 3] {
        let (start, size) = if axis == 0 { (self.x, self.w) } else { (self.y, self.h) };
        [start, start + size / 2.0, start + size]
    }
}

/// A line that a dragged part snapped to, for the host to draw while the part moves.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Guide {
    /// A vertical line at this `x`.
    Vertical(f64),
    /// A horizontal line at this `y`.
    Horizontal(f64),
}

/// Where a dragged part goes, and the lines it snapped to.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapped {
    /// The part's rectangle.
    pub area: Box,
    /// The lines its edges or middle lie on.
    pub guides: Vec<Guide>,
}

/// Move `area` so that its left edge, middle or right edge, and its top, middle or bottom, lie on the nearest line
/// within [`SNAP_DISTANCE`]: the panel's edges, its [`MARGIN`] and its middle, the canvas's edges and middle, and
/// the edges and middles of the `others`. Then keep it inside the panel. Each axis snaps on its own.
pub fn snap(area: Box, others: &[Box], panel: Box, canvas: Box) -> Snapped {
    let mut moved = area;
    let mut guides = Vec::new();
    for axis in 0..2 {
        let [first, middle, last] = panel.lines(axis);
        let mut targets = vec![first, first + MARGIN, middle, last - MARGIN, last];
        targets.extend(canvas.lines(axis));
        targets.extend(others.iter().flat_map(|other| other.lines(axis)));
        let edges = area.lines(axis);
        let best = targets
            .iter()
            .flat_map(|&target| edges.iter().map(move |&edge| (target - edge, target)))
            .filter(|(gap, _)| gap.abs() <= SNAP_DISTANCE)
            .min_by(|a, b| a.0.abs().total_cmp(&b.0.abs()));
        if let Some((gap, line)) = best {
            if axis == 0 {
                moved.x += gap;
                guides.push(Guide::Vertical(line));
            } else {
                moved.y += gap;
                guides.push(Guide::Horizontal(line));
            }
        }
    }
    let area = inside(moved, panel);
    // A part pushed back inside the panel no longer lies on the line it snapped to.
    guides.retain(|guide| match *guide {
        Guide::Vertical(x) => area.lines(0).iter().any(|edge| (edge - x).abs() < 1e-9),
        Guide::Horizontal(y) => area.lines(1).iter().any(|edge| (edge - y).abs() < 1e-9),
    });
    Snapped { area, guides }
}

/// `area` moved inside `panel`, or to its top left where it is larger.
fn inside(area: Box, panel: Box) -> Box {
    let x = area.x.min(panel.x + panel.w - area.w).max(panel.x);
    let y = area.y.min(panel.y + panel.h - area.h).max(panel.y);
    Box { x, y, ..area }
}

/// The parts the user moved and where to, saved as a map by [`Part::key`]. Parts left out stay where the host lays
/// them out.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(from = "BTreeMap<Part, [f64; 2]>", into = "BTreeMap<Part, [f64; 2]>")]
pub struct HudLayout {
    places: [Option<[f64; 2]>; Part::ALL.len()],
}

impl From<BTreeMap<Part, [f64; 2]>> for HudLayout {
    fn from(map: BTreeMap<Part, [f64; 2]>) -> Self {
        Self {
            places: Part::ALL.map(|part| map.get(&part).copied()),
        }
    }
}

impl From<HudLayout> for BTreeMap<Part, [f64; 2]> {
    fn from(layout: HudLayout) -> Self {
        Part::ALL
            .into_iter()
            .zip(layout.places)
            .filter_map(|(part, place)| Some((part, place?)))
            .collect()
    }
}

impl HudLayout {
    /// Whether no part has been moved.
    pub fn is_default(&self) -> bool {
        self.places.iter().all(Option::is_none)
    }

    /// Whether `part` has been moved.
    pub fn is_moved(&self, part: Part) -> bool {
        self.places[part as usize].is_some()
    }

    /// Where `part`, `size` pixels wide and high, goes on `panel`, or `None` where it stays in the host's layout.
    pub fn place(&self, part: Part, size: [f64; 2], panel: Box) -> Option<Box> {
        let [x, y] = self.places[part as usize]?;
        let [ax, ay] = part.anchor();
        let area = Box::new(
            panel.x + x * panel.w - ax * size[0],
            panel.y + y * panel.h - ay * size[1],
            size[0],
            size[1],
        );
        Some(inside(area, panel))
    }

    /// Keep `part` at `area` on `panel`.
    pub fn set(&mut self, part: Part, area: Box, panel: Box) {
        let [ax, ay] = part.anchor();
        let fraction = |offset: f64, size: f64| {
            if size > 0.0 {
                (offset / size).clamp(0.0, 1.0)
            } else {
                0.0
            }
        };
        let x = fraction(area.x + ax * area.w - panel.x, panel.w);
        let y = fraction(area.y + ay * area.h - panel.y, panel.h);
        self.places[part as usize] = Some([x, y]);
    }

    /// Put `part` back where the host lays it out.
    pub fn reset(&mut self, part: Part) {
        self.places[part as usize] = None;
    }

    /// Put every part back.
    pub fn clear(&mut self) {
        self.places = [None; Part::ALL.len()];
    }

    /// The layout with only placements that lie on the panel, as a saved file read from elsewhere may hold others.
    #[must_use]
    pub fn checked(mut self) -> Self {
        for place in &mut self.places {
            let on_panel = |[x, y]: [f64; 2]| (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y);
            *place = place.filter(|&point| on_panel(point));
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The cases the web's port of these rules is checked against too.
    #[test]
    fn both_hosts_snap_and_place_the_shared_cases_alike() {
        use serde_json::Value;
        let cases: Value = serde_json::from_str(include_str!("../tests/hud-snap.json")).unwrap();
        let boxed = |value: &Value| {
            let n: Vec<f64> = value.as_array().unwrap().iter().map(|n| n.as_f64().unwrap()).collect();
            Box::new(n[0], n[1], n[2], n[3])
        };
        let close = |a: Box, b: Box| {
            [a.x - b.x, a.y - b.y, a.w - b.w, a.h - b.h]
                .iter()
                .all(|d| d.abs() < 1e-6)
        };
        let (panel, canvas) = (boxed(&cases["panel"]), boxed(&cases["canvas"]));
        for case in cases["snap"].as_array().unwrap() {
            let others: Vec<Box> = case["others"].as_array().unwrap().iter().map(boxed).collect();
            let snapped = snap(boxed(&case["area"]), &others, panel, canvas);
            assert!(
                close(snapped.area, boxed(&case["area_after"])),
                "{}: {:?}",
                case["name"],
                snapped.area
            );
            let guides: Vec<Guide> = case["guides"]
                .as_array()
                .unwrap()
                .iter()
                .map(|guide| match (guide[0].as_str().unwrap(), guide[1].as_f64().unwrap()) {
                    ("vertical", x) => Guide::Vertical(x),
                    (_, y) => Guide::Horizontal(y),
                })
                .collect();
            assert_eq!(snapped.guides, guides, "{}", case["name"]);
        }
        for case in cases["place"].as_array().unwrap() {
            let part: Part = serde_json::from_value(case["part"].clone()).unwrap();
            let area = boxed(&case["area"]);
            let mut layout = HudLayout::default();
            layout.set(part, area, panel);
            let point = layout.places[part as usize].unwrap();
            let expected = [case["point"][0].as_f64().unwrap(), case["point"][1].as_f64().unwrap()];
            assert!((point[0] - expected[0]).abs() < 1e-12 && (point[1] - expected[1]).abs() < 1e-12);
            let placed = layout.place(part, [area.w, area.h], boxed(&case["larger"])).unwrap();
            assert!(close(placed, boxed(&case["placed"])), "{}: {placed:?}", case["name"]);
        }
    }

    const PANEL: Box = Box::new(0.0, 0.0, 1000.0, 600.0);
    const CANVAS: Box = Box::new(200.0, 0.0, 600.0, 600.0);

    #[test]
    fn a_part_snaps_to_the_nearest_edge_middle_or_margin_on_each_axis() {
        // The middle of a combo 4 pixels from the panel's middle, and its top 3 pixels below the margin.
        let combo = snap(Box::new(446.0, 27.0, 100.0, 40.0), &[], PANEL, CANVAS);
        assert_eq!((combo.area.x, combo.area.y), (450.0, 24.0));
        assert_eq!(combo.guides, [Guide::Vertical(500.0), Guide::Horizontal(24.0)]);
        // Farther than the snap distance it stays where it was dropped.
        let free = snap(Box::new(310.0, 330.0, 100.0, 40.0), &[], PANEL, CANVAS);
        assert_eq!((free.area.x, free.area.y, free.guides.len()), (310.0, 330.0, 0));
        // To another part's edges, the nearer one winning.
        let other = Box::new(40.0, 100.0, 200.0, 50.0);
        let below = snap(Box::new(45.0, 157.0, 120.0, 30.0), &[other], PANEL, CANVAS);
        assert_eq!((below.area.x, below.area.y), (40.0, 150.0));
    }

    #[test]
    fn a_part_stays_inside_the_panel_and_drops_a_guide_it_was_pushed_off() {
        let out = snap(Box::new(950.0, -30.0, 100.0, 40.0), &[], PANEL, CANVAS);
        assert_eq!((out.area.x, out.area.y), (900.0, 0.0));
        // Its middle lay on the panel's right edge; pushed in, its right edge does.
        assert_eq!(out.guides, [Guide::Vertical(1000.0)]);
        let wide = snap(Box::new(10.0, 10.0, 1200.0, 40.0), &[], PANEL, CANVAS);
        assert_eq!(wide.area.x, 0.0);
    }

    #[test]
    fn a_placement_keeps_its_anchor_where_the_window_changes_size() {
        let mut layout = HudLayout::default();
        assert!(layout.is_default());
        layout.set(Part::Score, Box::new(600.0, 30.0, 200.0, 60.0), PANEL);
        // The score keeps its top right corner at 80 % across and 5 % down.
        let wide = Box::new(0.0, 0.0, 2000.0, 1200.0);
        assert_eq!(
            layout.place(Part::Score, [250.0, 60.0], wide),
            Some(Box::new(1350.0, 60.0, 250.0, 60.0))
        );
        assert_eq!(layout.place(Part::Title, [100.0, 20.0], wide), None);
        // Grown past the panel, it is pushed back in.
        assert_eq!(layout.place(Part::Score, [1900.0, 60.0], wide).map(|b| b.x), Some(0.0));
        layout.reset(Part::Score);
        assert!(layout.is_default());
    }

    #[test]
    fn the_saved_layout_is_a_map_of_part_names_and_drops_places_off_the_panel() {
        let mut layout = HudLayout::default();
        layout.set(Part::Combo, Box::new(450.0, 280.0, 100.0, 40.0), PANEL);
        let text = serde_json::to_string(&layout).unwrap();
        assert_eq!(text, r#"{"combo":[0.5,0.5]}"#);
        let read: HudLayout = serde_json::from_str(r#"{"combo":[0.5,0.5],"title":[2,0.1]}"#).unwrap();
        assert_eq!(read.checked(), layout);
        assert!(serde_json::from_str::<HudLayout>(r#"{"pause":[0.5,0.5]}"#).is_err());
    }
}
