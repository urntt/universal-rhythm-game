//! Snapping beats to a grid of beat divisions while placing and moving notes (D178), so that notes land exactly on
//! the rhythm, also when they are dragged with a finger.
//!
//! A [`Grid`] divides each beat into equal parts, counted from beat 0: 4 is sixteenth notes in 4/4, 3 eighth-note
//! triplets, 1 whole beats. Any whole number of divisions works, so swing and unusual tuplets can be placed too;
//! [`COMMON_DIVISIONS`] are the ones the editor offers first. Beats stay exact fractions throughout.
//!
//! - [`Grid::snap`] moves a beat to the nearest grid line, and [`Grid::step`] moves a selection by whole grid
//!   steps, as arrow keys or nudge buttons do.
//! - [`Grid::snap_in_bars`] and [`Grid::step_in_bars`] count the grid lines from the start of each bar under the
//!   chart's time signatures instead (D238), so that a quarter-note grid in 7/8 starts again at every bar line.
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
use urg_urc::meter::{self, BarRun, Meter};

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

    /// The grid line nearest to `beat`, with the lines counted from the start of each bar under `meters` (D238).
    /// The end of a bar is always a line, also when the grid does not divide the bar evenly. As with
    /// [`Grid::snap`], a beat halfway between two lines goes to the later one and a beat before 0 goes to 0.
    ///
    /// Without time signatures every bar is 4/4, so the lines are the same as those of [`Grid::snap`].
    ///
    /// # Errors
    ///
    /// [`SnapError::Beat`] when the beat or a bar number does not fit.
    pub fn snap_in_bars(self, meters: &[Meter], beat: Rational) -> Result<Rational, SnapError> {
        if beat <= Rational::ZERO {
            return Ok(Rational::ZERO);
        }
        let bars = Bars::new(meters)?;
        let (number, within) = bars.locate(beat)?;
        let bar = bars.bar(number)?;
        let lower = Rational::new(within.checked_mul(Rational::from(self.0))?.floor(), self.0.into())?;
        let upper = lower.checked_add(self.step_length())?.min(bar.length);
        let nearest = if upper.checked_sub(within)? <= within.checked_sub(lower)? {
            upper
        } else {
            lower
        };
        Ok(bar.start.checked_add(nearest)?)
    }

    /// Moves `beat` by `steps` grid steps, later for positive steps, with the lines counted from the start of each
    /// bar under `meters` (D238). Each bar line is one step, also when the grid does not divide the bar evenly, so
    /// steps never skip a bar line. As with [`Grid::step`], a beat between lines first goes to the line on the side
    /// it moves to, which counts as the first step, and the result does not go before 0.
    ///
    /// # Errors
    ///
    /// [`SnapError::Beat`] when the result or a bar number does not fit.
    pub fn step_in_bars(self, meters: &[Meter], beat: Rational, steps: i64) -> Result<Rational, SnapError> {
        if steps == 0 {
            return self.snap_in_bars(meters, beat);
        }
        let overflow = || SnapError::Beat(RationalError::Overflow);
        let divisions = i128::from(self.0);
        let bars = Bars::new(meters)?;
        let (mut number, within) = bars.locate(beat)?;
        let scaled = within.checked_mul(Rational::from(self.0))?;
        let mut line = if steps > 0 { scaled.floor() } else { scaled.ceil() };
        let mut left = i128::from(steps).abs();
        if steps > 0 {
            loop {
                let lines = bars.bar(number)?.lines(divisions)?;
                if left < lines - line {
                    line += left;
                    break;
                }
                left -= lines - line;
                number = number.checked_add(1).ok_or_else(overflow)?;
                line = 0;
                // Skip whole bars of the same signature at once, leaving out the last bar of a run, which may be
                // cut short by the next signature.
                let index = bars.run_of(number);
                let run = bars.runs[index];
                let per_bar = Bar::full(run).lines(divisions)?;
                let mut whole = left / per_bar;
                if let Some(next) = bars.runs.get(index + 1) {
                    whole = whole.min(i128::from(next.first_bar) - i128::from(number) - 1).max(0);
                }
                let whole = i64::try_from(whole).map_err(|_| overflow())?;
                number = number.checked_add(whole).ok_or_else(overflow)?;
                left -= i128::from(whole) * per_bar;
            }
        } else {
            loop {
                if left <= line {
                    line -= left;
                    break;
                }
                left -= line;
                if number <= 0 {
                    return Ok(Rational::ZERO);
                }
                number -= 1;
                let bar = bars.bar(number)?;
                line = bar.lines(divisions)?;
                let run = bars.runs[bars.run_of(number)];
                if bar.length == run.length {
                    // Every earlier bar of the same run is whole, so whole bars can be skipped at once.
                    let per_bar = line;
                    let room = i128::from(number) - i128::from(run.first_bar.max(0));
                    let whole = i64::try_from((left / per_bar).min(room)).map_err(|_| overflow())?;
                    number -= whole;
                    left -= i128::from(whole) * per_bar;
                }
            }
        }
        let bar = bars.bar(number)?;
        let offset = Rational::new(line, divisions)?.min(bar.length);
        Ok(bar.start.checked_add(offset)?.max(Rational::ZERO))
    }
}

/// The bars of a chart under its time signatures, for counting grid lines from each bar line (D238).
struct Bars {
    runs: Vec<BarRun>,
}

/// One bar: where it starts and how long it really is, since the last bar before a time signature that does not
/// fall on a bar line is cut short.
#[derive(Debug, Clone, Copy)]
struct Bar {
    start: Rational,
    length: Rational,
}

impl Bar {
    /// A bar of a run that is not cut short.
    fn full(run: BarRun) -> Self {
        Self {
            start: run.start,
            length: run.length,
        }
    }

    /// The number of grid lines in the bar after its start, the bar's end included.
    fn lines(self, divisions: i128) -> Result<i128, SnapError> {
        Ok(self.length.checked_mul(Rational::new(divisions, 1)?)?.ceil())
    }
}

impl Bars {
    fn new(meters: &[Meter]) -> Result<Self, SnapError> {
        Ok(Self {
            runs: meter::runs(meters)?,
        })
    }

    /// The index of the run that bar `number` belongs to.
    fn run_of(&self, number: i64) -> usize {
        self.runs.iter().rposition(|run| run.first_bar <= number).unwrap_or(0)
    }

    /// Bar `number`, counted from 0.
    fn bar(&self, number: i64) -> Result<Bar, SnapError> {
        let index = self.run_of(number);
        let run = self.runs[index];
        let bars = Rational::new(i128::from(number) - i128::from(run.first_bar), 1)?;
        let start = run.start.checked_add(bars.checked_mul(run.length)?)?;
        let mut length = run.length;
        if let Some(next) = self.runs.get(index + 1)
            && next.first_bar == number + 1
        {
            length = length.min(next.start.checked_sub(start)?);
        }
        Ok(Bar { start, length })
    }

    /// The number of the bar that `beat` falls in and how far into that bar it lies.
    fn locate(&self, beat: Rational) -> Result<(i64, Rational), SnapError> {
        let run = self
            .runs
            .iter()
            .rev()
            .find(|run| run.start <= beat)
            .unwrap_or(&self.runs[0]);
        let since = beat.checked_sub(run.start)?;
        let bars = since.checked_div(run.length)?.floor();
        let within = since.checked_sub(Rational::new(bars, 1)?.checked_mul(run.length)?)?;
        let bars = i64::try_from(bars).map_err(|_| RationalError::Overflow)?;
        Ok((run.first_bar.checked_add(bars).ok_or(RationalError::Overflow)?, within))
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

    fn meter(beat: &str, numerator: u32, denominator: u32) -> Meter {
        Meter {
            beat: r(beat),
            numerator,
            denominator,
        }
    }

    #[test]
    fn grid_lines_start_again_at_each_bar_line() {
        let seven_eight = [meter("0", 7, 8)];
        let quarters = Grid::new(1).unwrap();
        assert_eq!(quarters.snap(r("4.4")).unwrap(), r("4"), "counted from beat 0");
        assert_eq!(
            quarters.snap_in_bars(&seven_eight, r("4.4")).unwrap(),
            r("4.5"),
            "counted from the bar line"
        );
        assert_eq!(
            quarters.snap_in_bars(&seven_eight, r("3.4")).unwrap(),
            r("3.5"),
            "the bar's end is a line"
        );
        assert_eq!(quarters.snap_in_bars(&seven_eight, r("3.2")).unwrap(), r("3"));
        let steps: Vec<_> = (1..=6)
            .map(|steps| quarters.step_in_bars(&seven_eight, Rational::ZERO, steps).unwrap())
            .collect();
        assert_eq!(steps, [r("1"), r("2"), r("3"), r("3.5"), r("4.5"), r("5.5")]);
        assert_eq!(quarters.step_in_bars(&seven_eight, r("4.5"), -1).unwrap(), r("3.5"));
        assert_eq!(quarters.step_in_bars(&seven_eight, r("4.5"), -2).unwrap(), r("3"));
        assert_eq!(
            quarters.step_in_bars(&seven_eight, r("4"), 1).unwrap(),
            r("4.5"),
            "between lines"
        );
        assert_eq!(
            quarters.step_in_bars(&seven_eight, r("4"), -1).unwrap(),
            r("3.5"),
            "between lines"
        );
        assert_eq!(quarters.step_in_bars(&seven_eight, r("4.4"), 0).unwrap(), r("4.5"));
    }

    #[test]
    fn a_bar_cut_short_by_a_new_signature_ends_on_a_line() {
        // 4/4 from the start and 3/4 from beat 5.5, so bar 1 runs from beat 4 to 5.5.
        let meters = [meter("0", 4, 4), meter("5.5", 3, 4)];
        let quarters = Grid::new(1).unwrap();
        assert_eq!(quarters.step_in_bars(&meters, r("4"), 2).unwrap(), r("5.5"));
        assert_eq!(quarters.step_in_bars(&meters, r("4"), 3).unwrap(), r("6.5"));
        assert_eq!(quarters.step_in_bars(&meters, r("6.5"), -2).unwrap(), r("5"));
        assert_eq!(quarters.snap_in_bars(&meters, r("5.3")).unwrap(), r("5.5"));
        assert_eq!(
            quarters.snap_in_bars(&meters, r("7")).unwrap(),
            r("7.5"),
            "halfway goes later"
        );
    }

    #[test]
    fn long_steps_skip_whole_bars_and_stop_at_zero() {
        let seven_eight = [meter("0", 7, 8)];
        let quarters = Grid::new(1).unwrap();
        // Each 7/8 bar takes four steps: three quarters and the half quarter up to the next bar line.
        let far = quarters.step_in_bars(&seven_eight, Rational::ZERO, 1_000_000).unwrap();
        assert_eq!(far, Rational::from(875_000));
        assert_eq!(
            quarters.step_in_bars(&seven_eight, far, -1_000_000).unwrap(),
            Rational::ZERO
        );
        assert_eq!(
            quarters.step_in_bars(&seven_eight, far, -1_000_001).unwrap(),
            Rational::ZERO
        );
        assert_eq!(
            quarters.step_in_bars(&seven_eight, r("-1"), -1).unwrap(),
            Rational::ZERO
        );
        assert_eq!(quarters.snap_in_bars(&seven_eight, r("-1")).unwrap(), Rational::ZERO);
        let bars = Rational::from(i64::MAX / 4);
        let farthest = bars * r("7/2") + Rational::from(3);
        assert_eq!(
            quarters.step_in_bars(&seven_eight, Rational::ZERO, i64::MAX).unwrap(),
            farthest
        );
    }

    proptest::proptest! {
        /// Without time signatures, or with 4/4 only, the lines counted from each bar line are those counted from
        /// beat 0.
        #[test]
        fn common_time_lines_are_the_plain_lines(
            num in -1_000i64..100_000,
            den in 1i64..500,
            divisions in 1u32..200,
            steps in -50i64..50,
        ) {
            let grid = Grid::new(divisions).unwrap();
            let beat = Rational::new(num.into(), den.into()).unwrap();
            for meters in [&[][..], &[Meter::COMMON][..]] {
                proptest::prop_assert_eq!(grid.snap_in_bars(meters, beat).unwrap(), grid.snap(beat).unwrap());
                proptest::prop_assert_eq!(
                    grid.step_in_bars(meters, beat, steps).unwrap(),
                    grid.step(beat, steps).unwrap()
                );
            }
        }

        /// Under any time signatures, a snapped beat is on a line counted from its bar line, no further than half a
        /// step away, and stepping it there and back returns to it.
        #[test]
        fn bar_lines_restart_the_grid(
            signatures in proptest::collection::vec((0i64..80, 1u32..13, 0u32..4), 0..5),
            num in 0i64..40_000,
            den in 1i64..200,
            divisions in 1u32..50,
            steps in 1i64..200,
        ) {
            let mut meters: Vec<Meter> = signatures
                .into_iter()
                .map(|(halves, numerator, power)| Meter {
                    beat: Rational::new(halves.into(), 2).unwrap(),
                    numerator,
                    denominator: 2 << power,
                })
                .collect();
            meters.sort_by_key(|meter| meter.beat);
            let grid = Grid::new(divisions).unwrap();
            let beat = Rational::new(num.into(), den.into()).unwrap();
            let snapped = grid.snap_in_bars(&meters, beat).unwrap();
            let within = meter::position(&meters, snapped).unwrap().beat;
            proptest::prop_assert!(grid.contains(within));
            let half = grid.step_length() / Rational::from(2);
            proptest::prop_assert!((snapped - beat).abs() <= half);
            let later = grid.step_in_bars(&meters, snapped, steps).unwrap();
            proptest::prop_assert!(later > snapped);
            proptest::prop_assert_eq!(grid.step_in_bars(&meters, later, -steps).unwrap(), snapped);
        }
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
