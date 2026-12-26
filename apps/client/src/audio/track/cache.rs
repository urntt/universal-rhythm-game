//! Keep recently decoded source samples without reading extra packets on a cold seek.

use std::collections::{TryReserveError, VecDeque};
use std::num::NonZeroU32;
use std::ops::Range;

use urg_audio::loading::Limits;
use urg_audio::stretch::Stereo;

struct Block {
    index: usize,
    samples: Box<[Stereo]>,
    // A seek can land anywhere in the block. Missing sections, including old data left
    // after recycling a block, must never be mistaken for silence in the recording.
    valid: Vec<Range<usize>>,
}

impl Block {
    fn write(&mut self, offset: usize, data: &[Stereo]) {
        let mut range = offset..offset + data.len();
        self.samples[range.clone()].copy_from_slice(data);
        let first = self.valid.partition_point(|part| part.end < range.start);
        let last = self.valid.partition_point(|part| part.start <= range.end);
        if first < last {
            range.start = range.start.min(self.valid[first].start);
            range.end = range.end.max(self.valid[last - 1].end);
        }
        self.valid.splice(first..last, [range]);
    }

    fn read(&self, offset: usize) -> &[Stereo] {
        self.valid
            .iter()
            .find(|part| part.contains(&offset))
            .map_or(&[], |part| &self.samples[offset..part.end])
    }
}

pub(super) struct Cache {
    width: usize,
    slots: usize,
    recent: VecDeque<Block>,
}

impl Cache {
    pub(super) fn new(rate: NonZeroU32, bytes: usize) -> Option<Self> {
        let width = (Limits::default().chunk_seconds * f64::from(rate.get())).ceil() as usize;
        // Also bound bookkeeping for files declaring implausibly low sample rates.
        let slots = (bytes / size_of::<Stereo>() / width).min(4096);
        (slots > 0).then(|| Self {
            width,
            slots,
            recent: VecDeque::new(),
        })
    }

    fn find(&mut self, index: usize) -> Option<Block> {
        let at = self.recent.iter().position(|b| b.index == index)?;
        self.recent.remove(at)
    }

    fn block(&mut self, index: usize) -> Result<Block, TryReserveError> {
        if let Some(block) = self.find(index) {
            return Ok(block);
        }
        if self.recent.len() == self.slots
            && let Some(mut block) = self.recent.pop_back()
        {
            block.index = index;
            block.valid.clear();
            return Ok(block);
        }
        let mut samples = Vec::new();
        samples.try_reserve_exact(self.width)?;
        samples.resize(self.width, [0.0; 2]);
        Ok(Block {
            index,
            samples: samples.into_boxed_slice(),
            valid: Vec::new(),
        })
    }

    pub(super) fn save(&mut self, mut first: usize, mut samples: &[Stereo]) -> Result<(), TryReserveError> {
        while !samples.is_empty() {
            let mut block = self.block(first / self.width)?;
            let offset = first % self.width;
            let count = (self.width - offset).min(samples.len());
            block.write(offset, &samples[..count]);
            self.recent.push_front(block);
            first += count;
            samples = &samples[count..];
        }
        Ok(())
    }

    // Called only when the sliding window needs refilling, never on each sample.
    pub(super) fn append(&mut self, range: Range<usize>, out: &mut Vec<Stereo>) {
        let mut next = range.start;
        while next < range.end {
            let Some(block) = self.find(next / self.width) else {
                break;
            };
            let data = block.read(next % self.width);
            let count = data.len().min(range.end - next);
            out.extend_from_slice(&data[..count]);
            self.recent.push_front(block);
            if count == 0 {
                break;
            }
            next += count;
        }
    }
}
