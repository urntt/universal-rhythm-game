//! Touch calibration (D183), as VISION's latency and device calibration describes it: correcting where touches land
//! and how large and far the judgment areas reach, for each input device.
//!
//! A [`Calibration`] maps a raw touch, in CSS pixels, to where the player meant to touch: `corrected = (raw - offset)
//! / scale` on each axis. It also scales the judgment areas and lets touches just outside the outermost areas still
//! count, by [`Calibration::border`] pixels. A host keeps one calibration per device, by whatever ID it gives the
//! device.
//!
//! [`fit`] finds the offset and scale from targets the player touched, with a least-squares line per axis. One
//! target position per axis gives the offset only; two or more give the scale too. The fit only suggests: the player
//! starts it in the calibration center and decides whether to keep it.
//!
//! ```
//! use urg_input::touch::{Calibration, Point, Sample, fit};
//!
//! // Every touch lands 6 pixels right of and 4 below the target.
//! let samples: Vec<Sample> = [(100.0, 100.0), (300.0, 120.0), (200.0, 400.0)]
//!     .into_iter()
//!     .map(|(x, y)| Sample { target: Point { x, y }, touch: Point { x: x + 6.0, y: y + 4.0 } })
//!     .collect();
//! let found = fit(&samples).expect("a fit");
//! let calibration = Calibration { offset_x: found.offset_x, offset_y: found.offset_y, ..Calibration::default() };
//! let corrected = calibration.correct(Point { x: 56.0, y: 54.0 });
//! assert!((corrected.x - 50.0).abs() < 1e-9 && (corrected.y - 50.0).abs() < 1e-9);
//! ```

use serde::{Deserialize, Serialize};

/// The largest touch offset, in CSS pixels, either way.
pub const MAX_OFFSET: f64 = 200.0;
/// The smallest touch scale.
pub const MIN_SCALE: f64 = 0.8;
/// The largest touch scale.
pub const MAX_SCALE: f64 = 1.25;
/// The smallest judgment area scale.
pub const MIN_AREA_SCALE: f64 = 0.5;
/// The largest judgment area scale.
pub const MAX_AREA_SCALE: f64 = 2.0;
/// The widest border outside the outermost judgment areas, in CSS pixels.
pub const MAX_BORDER: f64 = 200.0;

/// A position in CSS pixels.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// From the left.
    pub x: f64,
    /// From the top.
    pub y: f64,
}

/// How touches on one device are corrected.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Calibration {
    /// How far right touches land from where they are meant, from -[`MAX_OFFSET`] to [`MAX_OFFSET`].
    pub offset_x: f64,
    /// How far down touches land from where they are meant.
    pub offset_y: f64,
    /// How much wider touches spread than meant, from [`MIN_SCALE`] to [`MAX_SCALE`].
    pub scale_x: f64,
    /// How much taller touches spread than meant.
    pub scale_y: f64,
    /// How large judgment areas are drawn and judged, from [`MIN_AREA_SCALE`] to [`MAX_AREA_SCALE`].
    pub area_scale: f64,
    /// How far outside the outermost judgment areas a touch still counts, from 0 to [`MAX_BORDER`].
    pub border: f64,
}

impl Default for Calibration {
    fn default() -> Self {
        Self {
            offset_x: 0.0,
            offset_y: 0.0,
            scale_x: 1.0,
            scale_y: 1.0,
            area_scale: 1.0,
            border: 0.0,
        }
    }
}

/// A calibration setting out of range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Problem {
    /// An offset is not within [`MAX_OFFSET`].
    Offset,
    /// A scale is not from [`MIN_SCALE`] to [`MAX_SCALE`].
    Scale,
    /// The area scale is not from [`MIN_AREA_SCALE`] to [`MAX_AREA_SCALE`].
    AreaScale,
    /// The border is not from 0 to [`MAX_BORDER`].
    Border,
}

impl Calibration {
    /// The settings out of range.
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        if ![self.offset_x, self.offset_y]
            .iter()
            .all(|offset| (-MAX_OFFSET..=MAX_OFFSET).contains(offset))
        {
            problems.push(Problem::Offset);
        }
        if ![self.scale_x, self.scale_y]
            .iter()
            .all(|scale| (MIN_SCALE..=MAX_SCALE).contains(scale))
        {
            problems.push(Problem::Scale);
        }
        if !(MIN_AREA_SCALE..=MAX_AREA_SCALE).contains(&self.area_scale) {
            problems.push(Problem::AreaScale);
        }
        if !(0.0..=MAX_BORDER).contains(&self.border) {
            problems.push(Problem::Border);
        }
        problems
    }

    /// Where a touch at `raw` was meant to land.
    pub fn correct(&self, raw: Point) -> Point {
        Point {
            x: (raw.x - self.offset_x) / self.scale_x,
            y: (raw.y - self.offset_y) / self.scale_y,
        }
    }

    /// This calibration with the offset and scale of `found`, keeping the area scale and the border.
    pub fn with_fit(self, found: &Fit) -> Self {
        Self {
            offset_x: found.offset_x,
            offset_y: found.offset_y,
            scale_x: found.scale_x,
            scale_y: found.scale_y,
            ..self
        }
    }
}

/// A target the player was asked to touch, and where the touch landed.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    /// The target.
    pub target: Point,
    /// The touch.
    pub touch: Point,
}

/// The offset and scale [`fit`] found.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Fit {
    /// The horizontal offset.
    pub offset_x: f64,
    /// The vertical offset.
    pub offset_y: f64,
    /// The horizontal scale.
    pub scale_x: f64,
    /// The vertical scale.
    pub scale_y: f64,
    /// How far corrected touches still land from their targets, the root mean square in CSS pixels.
    pub error: f64,
    /// The number of samples.
    pub count: usize,
}

/// The offset and scale that best explain `samples`, or none for no samples or a position that is not a finite
/// number. The result may be out of range; [`Calibration::check`] says so.
pub fn fit(samples: &[Sample]) -> Option<Fit> {
    let finite = |point: Point| point.x.is_finite() && point.y.is_finite();
    if samples.is_empty()
        || !samples
            .iter()
            .all(|sample| finite(sample.target) && finite(sample.touch))
    {
        return None;
    }
    let (scale_x, offset_x) = line(samples.iter().map(|sample| (sample.target.x, sample.touch.x)));
    let (scale_y, offset_y) = line(samples.iter().map(|sample| (sample.target.y, sample.touch.y)));
    let calibration = Calibration {
        offset_x,
        offset_y,
        scale_x,
        scale_y,
        ..Calibration::default()
    };
    let squares: f64 = samples
        .iter()
        .map(|sample| {
            let corrected = calibration.correct(sample.touch);
            (corrected.x - sample.target.x).powi(2) + (corrected.y - sample.target.y).powi(2)
        })
        .sum();
    Some(Fit {
        offset_x,
        offset_y,
        scale_x,
        scale_y,
        error: (squares / samples.len() as f64).sqrt(),
        count: samples.len(),
    })
}

/// The least-squares `touch = scale * target + offset`, with the scale fixed at 1 when the targets do not spread
/// (all on one position, within a pixel).
fn line(pairs: impl Iterator<Item = (f64, f64)> + Clone) -> (f64, f64) {
    let count = pairs.clone().count() as f64;
    let mean_target = pairs.clone().map(|(target, _)| target).sum::<f64>() / count;
    let mean_touch = pairs.clone().map(|(_, touch)| touch).sum::<f64>() / count;
    let spread: f64 = pairs.clone().map(|(target, _)| (target - mean_target).powi(2)).sum();
    if spread / count < 1.0 {
        return (1.0, mean_touch - mean_target);
    }
    let together: f64 = pairs
        .map(|(target, touch)| (target - mean_target) * (touch - mean_touch))
        .sum();
    let scale = together / spread;
    (scale, mean_touch - scale * mean_target)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn sample(target: (f64, f64), touch: (f64, f64)) -> Sample {
        Sample {
            target: Point {
                x: target.0,
                y: target.1,
            },
            touch: Point { x: touch.0, y: touch.1 },
        }
    }

    #[test]
    fn one_target_gives_the_offset_only() {
        let found = fit(&[sample((10.0, 10.0), (13.0, 8.0)), sample((10.0, 10.0), (15.0, 8.0))]).unwrap();
        assert_eq!((found.scale_x, found.scale_y), (1.0, 1.0));
        assert_eq!((found.offset_x, found.offset_y), (4.0, -2.0));
        assert_eq!(found.error, 1.0);
        assert_eq!(found.count, 2);
        assert_eq!(fit(&[]), None);
        assert_eq!(fit(&[sample((f64::NAN, 0.0), (0.0, 0.0))]), None);
    }

    #[test]
    fn spread_touches_give_the_scale_and_the_check_flags_it() {
        let samples = [sample((0.0, 0.0), (0.0, 0.0)), sample((100.0, 100.0), (150.0, 100.0))];
        let found = fit(&samples).unwrap();
        assert!((found.scale_x - 1.5).abs() < 1e-12 && (found.scale_y - 1.0).abs() < 1e-12);
        let calibration = Calibration::default().with_fit(&found);
        assert_eq!(calibration.check(), [Problem::Scale]);
        let wide = Calibration {
            offset_y: 300.0,
            area_scale: 3.0,
            border: -1.0,
            ..Calibration::default()
        };
        assert_eq!(wide.check(), [Problem::Offset, Problem::AreaScale, Problem::Border]);
        assert!(Calibration::default().check().is_empty());
    }

    proptest! {
        #[test]
        fn a_steady_shift_and_stretch_is_undone(
            offset_x in -50.0_f64..50.0,
            offset_y in -50.0_f64..50.0,
            scale_x in 0.85_f64..1.2,
            scale_y in 0.85_f64..1.2,
            targets in prop::collection::vec((0.0_f64..1000.0, 0.0_f64..1000.0), 3..20),
        ) {
            let spread = |axis: fn(&(f64, f64)) -> f64| {
                let values: Vec<f64> = targets.iter().map(axis).collect();
                let mean = values.iter().sum::<f64>() / values.len() as f64;
                values.iter().map(|value| (value - mean).powi(2)).sum::<f64>() / values.len() as f64
            };
            prop_assume!(spread(|target| target.0) > 100.0 && spread(|target| target.1) > 100.0);
            let samples: Vec<Sample> = targets
                .iter()
                .map(|&(x, y)| sample((x, y), (x * scale_x + offset_x, y * scale_y + offset_y)))
                .collect();
            let found = fit(&samples).unwrap();
            prop_assert!(found.error < 1e-6);
            let calibration = Calibration::default().with_fit(&found);
            for item in &samples {
                let corrected = calibration.correct(item.touch);
                prop_assert!((corrected.x - item.target.x).abs() < 1e-6);
                prop_assert!((corrected.y - item.target.y).abs() < 1e-6);
            }
        }
    }
}
