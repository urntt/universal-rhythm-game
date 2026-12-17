//! Snapping beats to a grid of beat divisions while placing and moving notes (D178), so that notes land exactly on
//! the rhythm, also when they are dragged with a finger.
//!
//! A [`Grid`] divides each beat into equal parts, counted from beat 0: 4 is sixteenth notes in 4/4, 3 eighth-note
//! triplets, 1 whole beats. Any whole number of divisions works, so swing and unusual tuplets can be placed too;
//! [`COMMON_DIVISIONS`] are the ones the editor offers first. Beats stay exact fractions throughout.
//!
//! - [`Grid::snap`] moves a beat to the nearest grid line, and [`Grid::step`] moves a selection by whole grid
//!   steps, as arrow keys or nudge buttons do.
//! - [`Drag`] turns how far a pointer has moved into a beat. Its fine mode moves a quarter as far for the same
//!   distance and snaps to a grid four times as fine, so that a finger can place a note precisely.
//! - [`finest_division`] finds the coarsest grid that all the given beats are on, to show which grid an imported
//!   chart was written in.
//!
//! ```
//! use urg_core::Rational;
//! use urg_editor::snap::Grid;
//!
//! let triplets = Grid::new(3)?;
//! assert_eq!(triplets.snap("0.3".parse()?)?, "1/3".parse()?);
//! assert_eq!(triplets.step("1/3".parse()?, 2)?, Rational::ONE);
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_core::{Rational, RationalError};

/// The divisions per beat that the editor offers first, from whole beats to 1/64 beats, triplets included.
pub const COMMON_DIVISIONS: [u32; 12] = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32, 48, 64];

/// The most divisions per beat that a grid or [`finest_division`] works with.
pub const MAX_DIVISIONS: u32 = 1920;

/// How many times slower a fine drag moves, and how many times finer it snaps.
pub const FINE_FACTOR: u32 = 4;

/// Why a beat could not be snapped or moved.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SnapError {
    /// A grid has 0 divisions or more than [`MAX_DIVISIONS`].
    #[error("a grid needs 1 to {MAX_DIVISIONS} divisions per beat, not {0}")]
    Divisions(u32),
    /// A beat or distance does not fit.
    #[error("the beat is out of range: {0}")]
    Beat(#[from] RationalError),
}

/// A grid of equal divisions of each beat, counted from beat 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(try_from = "u32", into = "u32")]
pub struct Grid(u32);

impl Grid {
    /// A grid with `divisions` parts per beat.
    ///
    /// # Errors
    ///
    /// [`SnapError::Divisions`] for 0 or more than [`MAX_DIVISIONS`].
    pub fn new(divisions: u32) -> Result<Self, SnapError> {
        if (1..=MAX_DIVISIONS).contains(&divisions) {
            Ok(Self(divisions))
        } else {
            Err(SnapError::Divisions(divisions))
        }
    }

    /// The number of parts per beat.
    pub fn divisions(self) -> u32 {
        self.0
    }

    /// The length of one grid step in beats.
    pub fn step_length(self) -> Rational {
        Rational::new(1, self.0.into()).expect("divisions are positive")
    }

    /// The grid `FINE_FACTOR` times as fine, as fine drags use, up to [`MAX_DIVISIONS`].
    pub fn finer(self) -> Self {
        Self((self.0 * FINE_FACTOR).min(MAX_DIVISIONS))
    }

    /// The next of [`COMMON_DIVISIONS`] finer than this grid, or the finest of them.
    pub fn next_common(self) -> Self {
        let next = COMMON_DIVISIONS.iter().find(|&&divisions| divisions > self.0);
        Self(*next.unwrap_or(&COMMON_DIVISIONS[COMMON_DIVISIONS.len() - 1]))
    }

    /// The next of [`COMMON_DIVISIONS`] coarser than this grid, or whole beats.
    pub fn previous_common(self) -> Self {
        let previous = COMMON_DIVISIONS.iter().rev().find(|&&divisions| divisions < self.0);
        Self(*previous.unwrap_or(&COMMON_DIVISIONS[0]))
    }

    /// Whether `beat` is on a grid line.
    pub fn contains(self, beat: Rational) -> bool {
        i128::from(self.0) % beat.denom() == 0
    }

    /// The grid line nearest to `beat`. A beat halfway between two lines goes to the later one, and a beat before
    /// 0 goes to 0, since notes cannot come before the chart's start.
    ///
    /// # Errors
    ///
    /// [`SnapError::Beat`] when the beat is too large to snap.
    pub fn snap(self, beat: Rational) -> Result<Rational, SnapError> {
        Ok(beat.round_to(self.0.into())?.max(Rational::ZERO))
    }

    /// Moves `beat` by `steps` grid steps, later for positive steps. A beat between grid lines first goes to the
    /// line on the side it moves to, which counts as the first step. The result does not go before 0.
    ///
    /// # Errors
    ///
    /// [`SnapError::Beat`] when the result does not fit.
    pub fn step(self, beat: Rational, steps: i64) -> Result<Rational, SnapError> {
        let divisions = i128::from(self.0);
        let scaled = beat.checked_mul(Rational::from(self.0))?;
        let line = if self.contains(beat) || steps == 0 {
            scaled.checked_add(Rational::new(1, 2)?)?.floor()
        } else if steps > 0 {
            scaled.ceil() - 1
        } else {
            scaled.floor() + 1
        };
        let target = line.checked_add(steps.into()).ok_or(RationalError::Overflow)?;
        Ok(Rational::new(target, divisions)?.max(Rational::ZERO))
    }
}

impl TryFrom<u32> for Grid {
    type Error = SnapError;

    fn try_from(divisions: u32) -> Result<Self, SnapError> {
        Self::new(divisions)
    }
}

impl From<Grid> for u32 {
    fn from(grid: Grid) -> Self {
        grid.0
    }
}

/// A drag of notes along the timeline, from where it started.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Drag {
    /// The beat of the note held when the drag started.
    pub origin: Rational,
    /// How many pixels, or other screen units, one beat takes on the timeline.
    pub units_per_beat: f64,
    /// The grid to snap to, or `None` to place freely, on 1/[`MAX_DIVISIONS`] beats.
    pub grid: Option<Grid>,
}

impl Drag {
    /// The beat the held note goes to after the pointer has moved `distance` units along the timeline, later for
    /// positive distances. In `fine` mode the note moves [`FINE_FACTOR`] times less for the same distance and snaps
    /// to the grid that many times finer.
    ///
    /// # Errors
    ///
    /// [`SnapError::Beat`] when the distance is not finite or the result does not fit.
    pub fn beat(&self, distance: f64, fine: bool) -> Result<Rational, SnapError> {
        let factor = if fine { f64::from(FINE_FACTOR) } else { 1.0 };
        let moved = distance / self.units_per_beat / factor;
        if !moved.is_finite() {
            return Err(SnapError::Beat(RationalError::Overflow));
        }
        let free = Grid(MAX_DIVISIONS);
        let grid = match (self.grid, fine) {
            (Some(grid), true) => grid.finer(),
            (Some(grid), false) => grid,
            (None, _) => free,
        };
        let moved = Rational::new((moved * f64::from(MAX_DIVISIONS)).round() as i128, MAX_DIVISIONS.into())?;
        grid.snap(self.origin.checked_add(moved)?)
    }
}

/// The coarsest grid, of at most [`MAX_DIVISIONS`] divisions, that every beat in `beats` is on, or `None` when no
/// such grid exists. Whole beats only give a grid of 1.
pub fn finest_division(beats: impl IntoIterator<Item = Rational>) -> Option<Grid> {
    let mut divisions: i128 = 1;
    for beat in beats {
        let denom = beat.denom();
        divisions = divisions / gcd(divisions, denom) * denom;
        if divisions > i128::from(MAX_DIVISIONS) {
            return None;
        }
    }
    Some(Grid(u32::try_from(divisions).expect("checked against the maximum")))
}

fn gcd(mut a: i128, mut b: i128) -> i128 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(text: &str) -> Rational {
        text.parse().unwrap()
    }

    #[test]
    fn snap_goes_to_the_nearest_line() {
        let grid = Grid::new(4).unwrap();
        assert_eq!(grid.snap(r("0.3")).unwrap(), r("1/4"));
        assert_eq!(grid.snap(r("3/8")).unwrap(), r("1/2"), "halfway goes later");
        assert_eq!(grid.snap(r("-1/3")).unwrap(), Rational::ZERO);
        assert!(grid.contains(r("3/4")));
        assert!(!grid.contains(r("1/3")));
        assert_eq!(Grid::new(0), Err(SnapError::Divisions(0)));
        assert_eq!(
            Grid::new(MAX_DIVISIONS + 1),
            Err(SnapError::Divisions(MAX_DIVISIONS + 1))
        );
    }

    #[test]
    fn steps_count_from_the_line_in_the_direction() {
        let grid = Grid::new(4).unwrap();
        assert_eq!(grid.step(r("1/2"), 1).unwrap(), r("3/4"));
        assert_eq!(grid.step(r("1/2"), -3).unwrap(), Rational::ZERO, "stops at 0");
        assert_eq!(
            grid.step(r("0.3"), 1).unwrap(),
            r("1/2"),
            "off the grid, the next line is the first step"
        );
        assert_eq!(grid.step(r("0.3"), -1).unwrap(), r("1/4"));
        assert_eq!(grid.step(r("0.3"), 2).unwrap(), r("3/4"));
        assert_eq!(grid.step(r("0.3"), 0).unwrap(), r("1/4"));
    }

    #[test]
    fn common_divisions_go_up_and_down() {
        let grid = Grid::new(4).unwrap();
        assert_eq!(grid.next_common().divisions(), 6);
        assert_eq!(grid.previous_common().divisions(), 3);
        assert_eq!(Grid::new(5).unwrap().next_common().divisions(), 6);
        assert_eq!(Grid::new(64).unwrap().next_common().divisions(), 64);
        assert_eq!(Grid::new(1).unwrap().previous_common().divisions(), 1);
        assert_eq!(Grid::new(1000).unwrap().finer().divisions(), MAX_DIVISIONS);
        assert_eq!(grid.step_length(), r("1/4"));
        let json = serde_json::to_string(&grid).unwrap();
        assert_eq!(json, "4");
        assert!(serde_json::from_str::<Grid>("0").is_err());
    }

    #[test]
    fn drags_snap_and_fine_drags_move_less() {
        let drag = Drag {
            origin: Rational::from(2),
            units_per_beat: 100.0,
            grid: Some(Grid::new(4).unwrap()),
        };
        assert_eq!(drag.beat(60.0, false).unwrap(), r("5/2"));
        assert_eq!(
            drag.beat(60.0, true).unwrap(),
            r("17/8"),
            "0.15 beats later, on 1/16 beats"
        );
        assert_eq!(drag.beat(-1000.0, false).unwrap(), Rational::ZERO);
        let free = Drag { grid: None, ..drag };
        assert_eq!(free.beat(25.0, false).unwrap(), r("9/4"));
        assert!(drag.beat(f64::NAN, false).is_err());
    }

    #[test]
    fn the_finest_division_covers_every_beat() {
        assert_eq!(
            finest_division([r("1/2"), r("1/3"), Rational::from(5)])
                .unwrap()
                .divisions(),
            6
        );
        assert_eq!(finest_division([]).unwrap().divisions(), 1);
        assert_eq!(finest_division([r("1/1921")]), None);
    }

    proptest::proptest! {
        /// A snapped beat is on the grid, no further than half a step away, and stepping it there and back returns
        /// to it.
        #[test]
        fn snapping_stays_close(num in 0i64..100_000, den in 1i64..500, divisions in 1u32..200) {
            let grid = Grid::new(divisions).unwrap();
            let beat = Rational::new(num.into(), den.into()).unwrap();
            let snapped = grid.snap(beat).unwrap();
            proptest::prop_assert!(grid.contains(snapped));
            let half = grid.step_length() / Rational::from(2);
            proptest::prop_assert!((snapped - beat).abs() <= half);
            let later = grid.step(snapped, 3).unwrap();
            proptest::prop_assert_eq!(grid.step(later, -3).unwrap(), snapped);
        }
    }
}
