//! Bounded sampling of a slide's judgment areas, including all three arms of a fan.

use urg_core::Rational;
use urg_urc::geometry::{self, Path, SlideTiming};
use urg_urc::ring::Key;

use super::{LANE_SPACING, area_x, lane_x};
use crate::ConversionError;

/// Target gaps before thinning, in beats and lanes.
const STEP_BEATS: f64 = 1.0 / 8.0;
const STEP_LANES: f64 = 0.75;
/// The budget includes endpoints, even on tracks with more corners than this.
pub(super) const MAX_DRAGS_PER_TRACK: usize = 256;

#[derive(Clone, Copy)]
struct Corner {
    fraction: f64,
    x: f64,
    // Index on the unthinned polyline. A long track can have more steps than fit in a machine word.
    index: f64,
}

fn corners(
    start: Key,
    path: &Path,
    timing: &SlideTiming,
    beat_of: impl Fn(f64) -> Result<Rational, ConversionError>,
) -> Result<Vec<Corner>, ConversionError> {
    let visits = geometry::judgment_areas(path);
    let first_x = visits.first().map_or_else(|| lane_x(start), |visit| area_x(visit.area));
    let last = visits.len().saturating_sub(1);
    let mut result = vec![Corner {
        fraction: 0.0,
        x: first_x,
        index: 0.0,
    }];
    let mut previous = beat_of(0.0)?.to_f64();
    // A stationary path still needs a start and an end.
    for i in 1..=last.max(1) {
        let fraction = if i >= last {
            1.0
        } else {
            // The star can change speed at a joint. Area midpoints are distances, not elapsed times.
            timing.time_at(f64::midpoint(visits[i].enter, visits[i].leave))
        };
        let x = visits.get(i).map_or(first_x, |visit| area_x(visit.area));
        let beat = beat_of(fraction)?.to_f64();
        let before = result[i - 1];
        let steps = ((beat - previous) / STEP_BEATS)
            .ceil()
            .max(((x - before.x).abs() / (STEP_LANES * LANE_SPACING)).ceil())
            .max(1.0);
        result.push(Corner {
            fraction,
            x,
            index: before.index + steps,
        });
        previous = beat;
    }
    Ok(result)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Progress {
    Start,
    Along(usize),
    End,
}

#[derive(Clone, Copy)]
pub(super) struct Point {
    pub beat: Rational,
    pub x: f64,
    progress: Progress,
}

pub(super) struct Samples {
    pub points: Vec<Point>,
    pub thinned: bool,
}

/// Keep every visited area if possible. Otherwise sample the full polyline between each arm's endpoints.
/// Cumulative rounding shares a single budget across arms and edges, without a minimum cost per discarded corner.
pub(super) fn sample(
    start: Key,
    paths: &[(Path, SlideTiming)],
    beat_of: impl Fn(f64) -> Result<Rational, ConversionError>,
) -> Result<Samples, ConversionError> {
    let branches = paths
        .iter()
        .map(|(path, timing)| corners(start, path, timing, &beat_of))
        .collect::<Result<Vec<_>, _>>()?;
    let count: usize = branches.iter().map(Vec::len).sum();
    let keep_corners = count <= MAX_DRAGS_PER_TRACK;
    let reserved = if keep_corners { count } else { branches.len() * 2 };
    let requested: f64 = branches.iter().map(|arm| arm[arm.len() - 1].index + 1.0).sum();
    let available = (MAX_DRAGS_PER_TRACK - reserved) as f64;
    let wanted = (requested - reserved as f64).max(0.0);
    let scale = if wanted <= available { 1.0 } else { available / wanted };
    let mut assigned = 0;
    let mut weight = 0.0;
    let mut points = Vec::with_capacity((requested as usize).min(MAX_DRAGS_PER_TRACK));
    for arm in &branches {
        let start = points.len();
        let mut push = |fraction, x| -> Result<(), ConversionError> {
            // Within a single path the point order is meaningful even for instantaneous sections.
            // Simultaneous fan arms have no relative path order. Keep their stable left-to-right order.
            let ordinal = if branches.len() == 1 { points.len() } else { 0 };
            points.push(Point {
                beat: beat_of(fraction)?,
                x,
                progress: Progress::Along(ordinal),
            });
            Ok(())
        };
        push(0.0, arm[0].x)?;
        let size = if keep_corners { 2 } else { arm.len() };
        for span in arm.windows(size) {
            let end = span[span.len() - 1];
            let width = end.index - span[0].index;
            weight += (width - 1.0).max(0.0);
            let quota = (weight * scale).round().min(available) as u32;
            let intervals = quota - assigned + 1;
            assigned = quota;
            let mut edge = 1;
            for i in 1..intervals {
                let rank = span[0].index + f64::from(i) * width / f64::from(intervals);
                while edge + 1 < span.len() && span[edge].index < rank {
                    edge += 1;
                }
                let (a, b) = (span[edge - 1], span[edge]);
                let share = (rank - a.index) / (b.index - a.index);
                let fraction = a.fraction + (b.fraction - a.fraction) * share;
                push(fraction, a.x + (b.x - a.x) * share)?;
            }
            // Keep endpoints exact, even if interpolating to 1.0 would round back into the time grid.
            push(end.fraction, end.x)?;
        }
        let end = points.len() - 1;
        points[start].progress = Progress::Start;
        points[end].progress = Progress::End;
    }
    // Deduplicate coincident arms and corners by grid position, but retain a true endpoint for end flicks.
    points.sort_by(|a, b| a.beat.cmp(&b.beat).then(a.x.total_cmp(&b.x)));
    points.dedup_by(|later, earlier| {
        if later.beat != earlier.beat || (later.x - earlier.x).abs() >= 1e-6 {
            return false;
        }
        if later.progress == Progress::End {
            *earlier = *later;
        }
        true
    });
    points.sort_by_key(|point| (point.beat, point.progress));
    Ok(Samples {
        points,
        thinned: requested > MAX_DRAGS_PER_TRACK as f64,
    })
}
