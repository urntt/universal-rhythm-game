//! Retain exact frames near a loop start while the forward decoder is restarting.

use std::collections::BTreeMap;
use std::sync::Arc;

use urg_playback::LoopRange;
use urg_video::grid::Grid;

use super::Sample;

const MAX_BYTES: usize = 32 * 1024 * 1024;
const MAX_FRAMES: u64 = 300;

#[derive(Default)]
pub(super) struct LoopFrames {
    bounds: Option<(u64, u64)>,
    frames: BTreeMap<u64, Sample>,
    bytes: usize,
}

impl LoopFrames {
    pub(super) fn select(&mut self, range: Option<LoopRange>) -> bool {
        let bounds = range.and_then(|range| {
            let grid = Grid::default();
            let first = grid.frame_at(range.start().max(0.0))?;
            let last = grid.frame_at(range.end().next_down())?;
            Some((first, last))
        });
        if self.bounds == bounds {
            return false;
        }
        self.frames.clear();
        self.bytes = 0;
        self.bounds = bounds;
        true
    }

    pub(super) fn end_frame(&self) -> Option<u64> {
        self.bounds.map(|(_, last)| last)
    }

    pub(super) fn first_needed(&self, target: u64) -> Option<u64> {
        let (first, last) = self.bounds?;
        if !(first..=last).contains(&target) || self.complete() {
            return None;
        }
        let mut next = first;
        // A seek may have left holes before the last cached index.
        for &index in self.frames.keys() {
            if index != next {
                break;
            }
            next += 1;
        }
        Some(next)
    }

    pub(super) fn complete(&self) -> bool {
        let Some((first, last)) = self.bounds else { return false };
        let Some((&end, frame)) = self.frames.last_key_value() else {
            return false;
        };
        (end == last || frame.last) && self.frames.len() as u64 == end - first + 1
    }

    pub(super) fn get(&self, index: u64) -> Option<Sample> {
        self.covering(index).cloned()
    }

    // Only the terminal image covers more than one grid slot. A seek may leave
    // gaps anywhere before that image, including right at the loop start.
    fn covering(&self, index: u64) -> Option<&Sample> {
        let (first, last) = self.bounds?;
        if !(first..=last).contains(&index) {
            return None;
        }
        let (_, frame) = self.frames.range(..=index).next_back()?;
        frame.matches(index).then_some(frame)
    }

    // The grid can repeat a decoded image. Count its storage on the first
    // insertion and release the charge only when its last slot is evicted.
    fn unshared_bytes(&self, sample: &Sample) -> usize {
        if self
            .frames
            .values()
            .any(|frame| Arc::ptr_eq(&frame.image, &sample.image))
        {
            return 0;
        }
        sample.image.as_raw().len()
    }

    pub(super) fn insert(&mut self, sample: &Sample) {
        let Some((first, last)) = self.bounds else { return };
        // The entire loop may come after the video has ended.
        let index = sample.index.max(first);
        if !sample.matches(index) || index > last || index - first >= MAX_FRAMES || self.covering(index).is_some() {
            return;
        }
        // A seek can fill later slots first. Give the beginning priority, so it
        // can cover the cost of reopening even when the whole lap won't fit.
        let size = self.unshared_bytes(sample);
        if size > MAX_BYTES
            || (self.bytes + size > MAX_BYTES && self.frames.last_key_value().is_some_and(|(&last, _)| index > last))
        {
            return;
        }
        self.bytes += size;
        self.frames.insert(index, sample.clone());
        // A rewind can establish an earlier end. Discard the now redundant
        // entries after it, keeping one reference for the whole held interval.
        while self.bytes > MAX_BYTES
            || (sample.last && self.frames.last_key_value().is_some_and(|(&end, _)| end > index))
        {
            let Some((_, removed)) = self.frames.pop_last() else {
                break;
            };
            self.bytes -= self.unshared_bytes(&removed);
        }
    }
}

#[cfg(test)]
mod tests {
    use image::RgbaImage;

    use super::*;

    #[test]
    fn loop_indices_include_partial_first_and_last_frames_but_not_an_aligned_end() -> anyhow::Result<()> {
        let mut cache = LoopFrames::default();
        let mut sample = Sample {
            image: Arc::new(RgbaImage::new(2, 2)),
            index: 0,
            last: false,
        };
        cache.insert(&sample);
        assert!(cache.first_needed(0).is_none());
        assert_eq!(cache.bytes, 0);

        let range = Some(LoopRange::new(0.51, 0.6)?);
        cache.select(range);
        for index in 14..=18 {
            sample.index = index;
            cache.insert(&sample);
            cache.insert(&sample);
        }
        cache.select(range);
        assert!(cache.complete());
        assert!(cache.get(14).is_none());
        assert!(cache.get(18).is_none());
        assert_eq!(cache.frames.len(), 3);
        assert_eq!(cache.bytes, 16);
        assert!(cache.get(15).is_some_and(|s| Arc::ptr_eq(&sample.image, &s.image)));

        cache.select(Some(LoopRange::new(0.51, 0.61)?));
        assert!(!cache.complete());
        assert_eq!(cache.bytes, 0);
        cache.insert(&sample);
        assert!(cache.get(18).is_some());
        cache.select(None);
        assert_eq!(cache.bytes, 0);
        assert!(cache.get(18).is_none());

        cache.select(Some(LoopRange::new(-0.4, -0.2)?));
        assert!(cache.first_needed(0).is_none());
        cache.select(Some(LoopRange::new(-0.5, 0.01)?));
        sample.index = 0;
        cache.insert(&sample);
        assert!(cache.complete());
        Ok(())
    }

    #[test]
    fn a_cached_end_covers_the_rest_of_the_loop_without_hiding_earlier_gaps() -> anyhow::Result<()> {
        let mut cache = LoopFrames::default();
        cache.select(Some(LoopRange::new(1.0, 60.0)?));
        let mut end = Sample {
            index: 49,
            last: true,
            image: Arc::new(RgbaImage::new(2, 2)),
        };
        cache.insert(&end);
        assert_eq!(cache.first_needed(900), Some(30));
        assert!(cache.get(48).is_none());
        assert!(cache.get(1799).is_some_and(|s| Arc::ptr_eq(&s.image, &end.image)));
        assert!(cache.get(1800).is_none());

        // A later seek identifies an earlier end. No per-slot entries for long static tails.
        end.index = 31;
        cache.insert(&end);
        cache.insert(&Sample {
            index: 30,
            last: false,
            image: Arc::new(RgbaImage::new(2, 2)),
        });
        assert!(cache.complete());
        assert_eq!(cache.frames.len(), 2);
        assert_eq!(cache.bytes, 32);
        assert_eq!(cache.first_needed(31), None);
        assert!(cache.get(30).is_some_and(|s| !s.last));
        assert!(cache.get(32).is_some_and(|s| s.last));

        cache.select(Some(LoopRange::new(10.0, 11.0)?));
        cache.insert(&end);
        assert!(cache.complete());
        assert_eq!(cache.bytes, 16);
        assert!(cache.get(299).is_none());
        assert!(cache.get(300).is_some_and(|s| s.last));
        assert!(cache.get(329).is_some_and(|s| s.last));
        assert!(cache.get(330).is_none());
        Ok(())
    }

    #[test]
    fn evicting_a_repeated_tail_frees_bytes_only_after_the_last_reference() -> anyhow::Result<()> {
        let mut cache = LoopFrames::default();
        cache.select(Some(LoopRange::new(0.0, 2.0)?));
        let frame = |index| Sample {
            index,
            image: Arc::new(RgbaImage::new(1280, 720)),
            last: false,
        };
        for index in 1..=9 {
            cache.insert(&frame(index));
        }
        let mut repeat = cache.get(9).ok_or_else(|| anyhow::anyhow!("no final frame"))?;
        let used = cache.bytes;
        repeat.index = 10;
        repeat.last = true;
        cache.insert(&repeat);
        assert!(cache.get(10).is_some());
        assert!(cache.get(59).is_some());
        assert_eq!(cache.first_needed(59), Some(0));
        assert_eq!(cache.bytes, used);
        cache.insert(&frame(0));
        assert_eq!(cache.first_needed(0), Some(9));
        assert!(cache.get(9).is_none());
        assert!(cache.get(10).is_none());
        assert!(cache.get(59).is_none());
        assert_eq!(cache.bytes, used);
        Ok(())
    }

    #[test]
    fn late_frames_yield_to_the_start_even_if_a_seek_filled_the_byte_limit_first() -> anyhow::Result<()> {
        let mut cache = LoopFrames::default();
        cache.select(Some(LoopRange::new(0.0, 20.0)?));
        let capacity = MAX_BYTES / (1280 * 720 * 4);
        // Rotate through one more allocation than fits, so each insertion
        // competes with different images even when all pixels are identical.
        let images: Vec<_> = (0..=capacity).map(|_| Arc::new(RgbaImage::new(1280, 720))).collect();
        for index in (0..=MAX_FRAMES).rev() {
            cache.insert(&Sample {
                index,
                image: images[index as usize % images.len()].clone(),
                last: false,
            });
            assert!(cache.bytes <= MAX_BYTES);
        }
        assert_eq!(cache.bytes, capacity * 1280 * 720 * 4);
        assert_eq!(cache.frames.len(), capacity);
        assert_eq!(cache.first_needed(0), Some(capacity as u64));
        assert_eq!(cache.first_needed(600), None);
        assert!(cache.get(0).is_some());
        assert!(cache.get(capacity as u64).is_none());
        assert!(!cache.complete());

        cache.select(Some(LoopRange::new(0.0, 30.0)?));
        for index in 0..=MAX_FRAMES {
            cache.insert(&Sample {
                index,
                image: Arc::new(RgbaImage::new(1, 1)),
                last: false,
            });
        }
        assert_eq!(cache.frames.len() as u64, MAX_FRAMES);
        assert!(cache.get(MAX_FRAMES).is_none());
        assert!(!cache.complete());
        Ok(())
    }
}
