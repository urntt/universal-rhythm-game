//! A single forward decoder. Large skips reopen on an integral second and preserve
//! the phase of the output grid. A direct jump past EOF also needs the final image.

use std::sync::Arc;

use image::RgbaImage;
use urg_video::grid::Grid;

use super::ffmpeg::{Source, Start, Stream};
use super::{Issue, Sample};

pub(super) struct Decoder {
    // Drop the process before removing its input.
    stream: Option<Stream>,
    source: Source,
    hardware: bool,
    previous: Option<Sample>,
    tail: Option<Sample>,
}

impl Decoder {
    pub(super) fn new(source: Source, hardware: bool) -> Self {
        Self {
            source,
            hardware,
            stream: None,
            previous: None,
            tail: None,
        }
    }

    pub(super) fn next_index(&self) -> Option<u64> {
        self.stream.as_ref()?;
        self.previous.as_ref()?.index.checked_add(1)
    }

    pub(super) fn read(
        &mut self,
        target: u64,
        retain_from: Option<u64>,
        cancelled: impl Fn() -> bool,
        retain: impl Fn(&Sample),
    ) -> Result<Sample, Issue> {
        if let Some(current) = &self.previous
            && current.matches(target)
        {
            retain(current);
            return Ok(current.clone());
        }
        if let Some(last) = &self.tail
            && last.matches(target)
            && retain_from.is_none_or(|first| first >= last.index)
        {
            // A jump back to the known end can leave a pre-rewind process blocked on stdout.
            self.stream = None;
            self.previous = None;
            retain(last);
            return Ok(last.clone());
        }
        let mut result = self.decode(target, retain_from, &cancelled, &retain);
        if matches!(result, Err(Issue::Decode)) && self.source.retry_default_queue() {
            self.stream = None;
            result = self.decode(target, retain_from, &cancelled, &retain);
        }
        // Cancellation is checked between complete pipe frames. Once we know
        // the cursor, keep it for a pause or short seek. A distant request
        // will restart normally and decoding errors still retire the stream.
        if matches!(result, Err(Issue::Stopped)) && self.previous.is_some() {
            return result;
        }
        if result.is_err() {
            self.stream = None;
        }
        match result {
            Err(Issue::Decode | Issue::Timeout) if self.hardware && !cancelled() => {
                self.hardware = false;
                self.decode(target, retain_from, &cancelled, &retain)
            }
            result => result,
        }
    }

    fn decode(
        &mut self,
        target: u64,
        retain_from: Option<u64>,
        cancelled: &impl Fn() -> bool,
        retain: &impl Fn(&Sample),
    ) -> Result<Sample, Issue> {
        let grid = Grid::default();
        let next = self.next_index();
        let plan = grid.read(next, target);
        let mut first = target - plan.discard;
        if let Some(second) = plan.restart {
            self.stream = None;
            self.previous = None;
            if cancelled() {
                return Err(Issue::Stopped);
            }
            // Keep any frames required to fill the loop, but don't send the
            // preceding frames through the pipe or allocate images for them.
            let skip = retain_from.unwrap_or(target).clamp(first, target) - first;
            self.stream = Some(self.source.open(Start::At { second, skip }, self.hardware)?);
            first += skip;
        }
        for index in first..=target {
            let stream = self.stream.as_mut().ok_or(Issue::Decode)?;
            let frame = stream.next(cancelled)?;
            // A clean end on a seek past EOF also proves the output options were accepted.
            self.source.confirm_queue();
            let Some(frame) = frame else {
                self.stream = None;
                if cancelled() {
                    return Err(Issue::Stopped);
                }
                if self.previous.is_none() && plan.restart == Some(0) && first == 0 {
                    return Err(Issue::Decode);
                }
                let last = self.last_frame(index, cancelled)?;
                self.previous = None;
                retain(&last);
                return Ok(last);
            };
            let image = self.share(frame);
            let decoded = Sample {
                index,
                image,
                last: false,
            };
            // A later draw may skip several video frames during startup or fast playback.
            retain(&decoded);
            self.previous = Some(decoded);
        }
        self.previous.clone().ok_or(Issue::Decode)
    }

    // The final source frame can start between the last grid slot and EOF. Read it once
    // per clip, including across rewinds. A seek only establishes an upper bound on the
    // first empty slot, so a later lookup can move the bound earlier.
    fn last_frame(&mut self, index: u64, cancelled: &impl Fn() -> bool) -> Result<Sample, Issue> {
        if let Some(last) = &mut self.tail {
            last.index = last.index.min(index);
            return Ok(last.clone());
        }
        let mut stream = self.source.open(Start::Tail, self.hardware)?;
        let frame = stream.next(cancelled)?.ok_or(Issue::Decode)?;
        if stream.next(cancelled)?.is_some() {
            return Err(Issue::Decode);
        }
        let sample = Sample {
            index,
            image: self.share(frame),
            last: true,
        };
        self.tail = Some(sample.clone());
        Ok(sample)
    }

    // Compare adjacent slots on the decoder thread, outside the presentation lock.
    fn share(&self, frame: RgbaImage) -> Arc<RgbaImage> {
        match &self.previous {
            Some(prior) if prior.image.as_ref() == &frame => prior.image.clone(),
            _ => Arc::new(frame),
        }
    }
}
