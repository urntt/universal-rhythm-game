//! The single continuous Touch Hold voice follows the song clock, including seeks inside the body.

use std::sync::Arc;

use urg_playback::Offsets;

use crate::accents::{CYCLE, RELEASE, RISER, RISER_RATE, SUSTAIN};

use super::{CLIP_GAIN, Clip};

#[derive(Clone, Debug, Default)]
pub(super) struct Bank {
    pub clips: Arc<[Option<Clip>]>,
    pub holds: Arc<[[f64; 2]]>,
}

impl Bank {
    /// Apply the same offset to both ends. Do not borrow a hold from outside the current lap
    /// or move a head outside the seek window if its tap would stay at the original time.
    pub fn holds(&self, first: f64, end: f64, offsets: Offsets, rate: f64) -> Arc<[[f64; 2]]> {
        if offsets.hitsound == 0.0 || self.holds.is_empty() {
            return self.holds.clone();
        }
        let mut spans: Vec<[f64; 2]> = Vec::new();
        for &[start, stop] in self.holds.iter().filter(|s| s[1] > first && s[0] < end) {
            let shifted = offsets.hitsound_at(start, rate);
            let at = if start >= first && !(first..end).contains(&shifted) {
                start
            } else {
                shifted
            };
            let until = at + (stop - start);
            if until <= first {
                continue;
            }
            if let Some(last) = spans.last_mut()
                && at <= last[1]
            {
                last[1] = last[1].max(until);
            } else {
                spans.push([at, until]);
            }
        }
        spans.into()
    }
}

pub(super) fn voice(spans: &[[f64; 2]], at: f64, speed: f64) -> f32 {
    let Some(&[start, end]) = spans.get(spans.partition_point(|s| s[1] <= at)) else {
        return 0.0;
    };
    if at < start {
        return 0.0;
    }
    // Reconstruct the original phase on a seek or at A. Only the sustained tail wraps.
    let elapsed = (at - start) / speed;
    let time = if elapsed >= SUSTAIN {
        SUSTAIN + (elapsed - SUSTAIN) % CYCLE
    } else {
        elapsed
    };
    let index = time * f64::from(RISER_RATE);
    let repeat = (SUSTAIN * f64::from(RISER_RATE)) as usize;
    let a = RISER.get(index as usize).unwrap_or(&RISER[repeat]);
    let b = RISER.get(index as usize + 1).unwrap_or(&RISER[repeat]);
    let release = ((end - at) / speed / RELEASE).min(1.0);
    (a + (b - a) * index.fract() as f32) * release as f32 * CLIP_GAIN
}
