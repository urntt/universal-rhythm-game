//! Mapping a time on the video clock to a fixed-rate output frame.
//!
//! A decoder that resamples a variable-rate input must keep the same sampling phase
//! after every seek. Starting the resampler at an arbitrary time changes that phase.
//! Seek to an integral second, then discard frames up to the requested point instead.

use crate::sync::Thresholds;

/// A fixed number of output frames per second. The default preview cadence is 30 Hz.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Grid {
    fps: u32,
}

impl Default for Grid {
    fn default() -> Self {
        Self { fps: 30 }
    }
}

/// How to obtain a frame from a forward-only decoder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Read {
    /// Start a new stream at this whole second, or keep the existing stream.
    pub restart: Option<u64>,
    /// Number of decoded frames to discard before displaying the next one.
    pub discard: u64,
}

impl Grid {
    /// Use a custom integral output rate. A zero rate is invalid.
    pub const fn new(fps: u32) -> Option<Self> {
        if fps > 0 { Some(Self { fps }) } else { None }
    }

    /// Output frames per second, independently of playback speed and screen refresh.
    pub const fn fps(self) -> u32 {
        self.fps
    }

    /// Start time, in seconds, of a frame in this stream.
    pub fn time(self, index: u64) -> f64 {
        index as f64 / f64::from(self.fps)
    }

    /// Index of the frame covering `seconds`. Returns `None` before the clip, for invalid
    /// times or when the precision of a floating point timestamp cannot separate frames.
    pub fn frame_at(self, seconds: f64) -> Option<u64> {
        let scaled = seconds * f64::from(self.fps);
        if !(0.0..(1_u64 << 52) as f64).contains(&scaled) {
            return None;
        }
        // A rounded product can fall on either side of the boundary. Compare the adjacent
        // original timestamps so even the representable instant just before it stays earlier.
        let candidate = scaled as u64;
        Some(if self.time(candidate) > seconds {
            candidate.saturating_sub(1)
        } else if self.time(candidate + 1) <= seconds {
            candidate + 1
        } else {
            candidate
        })
    }

    /// Plan a read for `target`. `next` is the index of the first frame still available from
    /// the current decoder, or `None` if the decoder has not started or has reached EOF.
    ///
    /// ```rust
    /// use urg_video::grid::{Grid, Read};
    /// let grid = Grid::default();
    /// assert_eq!(grid.frame_at(1.3), Some(39));
    /// assert_eq!(grid.read(None, 39), Read { restart: Some(1), discard: 9 });
    /// assert_eq!(grid.read(Some(37), 39), Read { restart: None, discard: 2 });
    /// ```
    pub fn read(self, next: Option<u64>, target: u64) -> Read {
        if let Some(next) = next
            && let Some(discard) = target.checked_sub(next)
            && self.time(discard) <= Thresholds::default().seek_after
        {
            return Read { restart: None, discard };
        }
        let fps = u64::from(self.fps);
        Read {
            restart: Some(target / fps),
            discard: target % fps,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_boundary_and_its_immediate_predecessor_choose_different_frames() -> Result<(), &'static str> {
        for fps in [1, 24, 25, 30, 50, 60, 120, 144, 240] {
            let grid = Grid::new(fps).ok_or("invalid test rate")?;
            for index in 1..20_000 {
                let at = grid.time(index);
                assert_eq!(grid.frame_at(at), Some(index));
                assert_eq!(grid.frame_at(f64::from_bits(at.to_bits() - 1)), Some(index - 1));
            }
        }
        Ok(())
    }

    #[test]
    fn scrubs_wraps_and_long_jumps_restart_on_the_same_grid() {
        let grid = Grid::default();
        for next in [None, Some(0), Some(20), Some(4096), Some(u64::MAX)] {
            for target in [0, 1, 15, 16, 32, 33, 145, 4096, u64::MAX] {
                let step = grid.read(next, target);
                let base = step.restart.map(|s| s * u64::from(grid.fps())).or(next);
                assert_eq!(base.map(|i| i + step.discard), Some(target));
                assert!(step.discard < u64::from(grid.fps()));
            }
        }
        assert_eq!(grid.read(Some(25), 40).restart, None);
        assert_eq!(grid.read(Some(25), 41).restart, Some(1));
        assert_eq!(grid.read(Some(25), 24).restart, Some(0));
    }

    #[test]
    fn invalid_clocks_and_rates_never_launch_a_decode() {
        assert_eq!(Grid::new(0), None);
        for at in [-1.0, f64::NAN, f64::INFINITY, f64::MAX] {
            assert_eq!(Grid::default().frame_at(at), None);
        }
        assert_eq!(Grid::default().frame_at(0.0), Some(0));
    }
}
