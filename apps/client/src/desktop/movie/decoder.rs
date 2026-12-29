//! A single forward decoder. Large skips reopen on an integral second and preserve
//! the phase of the output grid. A direct jump past EOF also needs the final image.

use std::sync::Arc;

use urg_video::grid::Grid;

use super::ffmpeg::{Source, Start, Stream};
use super::{Issue, Sample};

pub(super) struct Decoder {
    // Drop the process before removing its input.
    stream: Option<Stream>,
    source: Source,
    hardware: bool,
    previous: Option<Sample>,
}

impl Decoder {
    pub(super) fn new(source: Source, hardware: bool) -> Self {
        Self {
            source,
            hardware,
            stream: None,
            previous: None,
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
        if let Some(last) = &self.previous
            && last.matches(target)
        {
            retain(last);
            return Ok(last.clone());
        }
        let result = self.decode(target, retain_from, &cancelled, &retain);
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
        let stream = self.stream.as_mut().ok_or(Issue::Decode)?;
        for index in first..=target {
            let Some(frame) = stream.next(cancelled)? else {
                self.stream = None;
                if let Some(sample) = &mut self.previous {
                    sample.last = true;
                    return Ok(sample.clone());
                }
                if cancelled() {
                    return Err(Issue::Stopped);
                }
                if plan.restart == Some(0) && first == 0 {
                    return Err(Issue::Decode);
                }
                // No frames after the requested second. Decode the tail with the original
                // timestamps. Its exact duration is unknown, so a backwards seek must recheck.
                let mut tail = self.source.open(Start::Tail, self.hardware)?;
                let mut image = None;
                while let Some(frame) = tail.next(cancelled)? {
                    image = Some(frame);
                }
                self.previous = Some(Sample {
                    index: target,
                    image: Arc::new(image.ok_or(Issue::Decode)?),
                    last: true,
                });
                break;
            };
            // Adjacent grid slots often represent the same source frame.
            // Compare on the decoder thread, outside the presentation lock.
            let image = match &self.previous {
                Some(prior) if prior.image.as_ref() == &frame => prior.image.clone(),
                _ => Arc::new(frame),
            };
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
}
