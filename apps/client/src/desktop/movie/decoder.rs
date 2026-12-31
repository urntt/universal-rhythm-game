//! A single forward decoder. Large skips reopen on an integral second and preserve
//! the phase of the output grid. A direct jump past EOF also needs the final image.

use std::sync::Arc;

use image::RgbaImage;
use urg_video::grid::Grid;

use super::backend::{Source, Start, Stream};
use super::{Issue, LoopRead, Sample};

struct Forward {
    pipe: Stream,
    // Inclusive upper bound given to FFmpeg at open, independent of later loop edits.
    through: Option<u64>,
}

// Reopening FFmpeg at a loop start takes a few hundred milliseconds on a busy
// machine, longer than the retained loop prefix lasts at a high rate. Open the
// next lap's process this many slots before the loop end, so its startup, seek
// and preroll overlap the end of the current lap (D801).
const SPARE_LEAD: u64 = 60;

// A process opened for the next lap. It blocks on its pipe until it is used.
struct Spare {
    first: u64,
    hardware: bool,
    forward: Forward,
}

pub(super) struct Decoder {
    // Drop the processes before removing their input.
    stream: Option<Forward>,
    spare: Option<Spare>,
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
            spare: None,
            previous: None,
            tail: None,
        }
    }

    /// Whether the clip is read by the system's decoder, as after FFmpeg failed (D833).
    #[cfg(test)]
    pub(super) fn uses_system(&self) -> bool {
        self.source.is_system()
    }

    #[cfg(test)]
    pub(super) fn has_spare(&self) -> bool {
        self.spare.is_some()
    }

    pub(super) fn next_index(&self) -> Option<u64> {
        self.stream.as_ref()?;
        self.previous.as_ref()?.index.checked_add(1)
    }

    pub(super) fn read(
        &mut self,
        target: u64,
        window: Option<LoopRead>,
        cancelled: impl Fn() -> bool,
        retain: impl Fn(&Sample),
    ) -> Result<Sample, Issue> {
        // Without a loop no lap follows, so an idle process prepared for one would wait until the next seek.
        if window.is_none() {
            self.spare = None;
        }
        if let Some(current) = &self.previous
            && current.matches(target)
        {
            retain(current);
            return Ok(current.clone());
        }
        if let Some(last) = &self.tail
            && last.matches(target)
            && window.is_none_or(|w| w.first_needed >= last.index)
        {
            // A jump back to the known end can leave a pre-rewind process blocked on stdout.
            self.stream = None;
            self.previous = None;
            retain(last);
            return Ok(last.clone());
        }
        let mut result = self.decode(target, window, &cancelled, &retain);
        if matches!(result, Err(Issue::Decode)) && self.source.retry_default_queue() {
            self.stream = None;
            result = self.decode(target, window, &cancelled, &retain);
        }
        // Cancellation is checked between complete pipe frames. Once we know
        // the cursor, keep it for a pause or short seek. A distant request
        // will restart normally and decoding errors still retire the stream.
        if matches!(result, Err(Issue::Stopped)) && self.previous.is_some() {
            return result;
        }
        if result.is_err() {
            self.stream = None;
            self.spare = None;
        }
        let result = match result {
            Err(Issue::Decode | Issue::Timeout) if self.hardware && !cancelled() => {
                self.hardware = false;
                self.decode(target, window, &cancelled, &retain)
            }
            result => result,
        };
        // FFmpeg failing partway hands the clip to the system's decoder, from the same position (D833).
        let result = match result {
            Err(Issue::Decode | Issue::Timeout | Issue::Missing) if !cancelled() && self.source.fall_back() => {
                self.stream = None;
                self.spare = None;
                self.previous = None;
                self.decode(target, window, &cancelled, &retain)
            }
            result => result,
        };
        result.map_err(|issue| self.source.reported(issue))
    }

    fn decode(
        &mut self,
        target: u64,
        window: Option<LoopRead>,
        cancelled: &impl Fn() -> bool,
        retain: &impl Fn(&Sample),
    ) -> Result<Sample, Issue> {
        // Disabling or extending a loop can put the request beyond the old
        // pipe's limit. Its deliberate end must never trigger a tail lookup.
        if self
            .stream
            .as_ref()
            .and_then(|s| s.through)
            .is_some_and(|last| target > last)
        {
            self.stream = None;
        }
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
            let skip = window.map_or(target, |w| w.first_needed).clamp(first, target) - first;
            first += skip;
            let through = window.map(|w| w.last);
            let spare = self.spare.take().filter(|spare| {
                spare.first == first && spare.forward.through == through && spare.hardware == self.hardware
            });
            if let Some(spare) = spare {
                self.stream = Some(spare.forward);
            } else {
                // Count output slots after the fps filter and the leading trim, including B's last visible slot.
                let frames = through.map(|last| last - first + 1);
                let pipe = self.source.open(Start::At { second, skip, frames }, self.hardware)?;
                self.stream = Some(Forward { pipe, through });
            }
        }
        for index in first..=target {
            let stream = self.stream.as_mut().ok_or(Issue::Decode)?;
            let frame = stream.pipe.next(cancelled)?;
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
            // A pipe opened before the loop was set or shortened may have a later limit.
            if stream.through == Some(index) || window.is_some_and(|w| w.last == index) {
                self.stream = None;
            }
            let image = self.share(frame);
            let decoded = Sample {
                index,
                image,
                last: false,
            };
            // A later draw may skip several video frames during startup or fast playback.
            retain(&decoded);
            self.previous = Some(decoded);
            if let Some(window) = window {
                self.prepare_lap(index, window);
            }
        }
        self.previous.clone().ok_or(Issue::Decode)
    }

    // Open the process the next lap will read from, unless one is ready. A
    // failure here only means the next lap opens on demand, as before.
    fn prepare_lap(&mut self, index: u64, window: LoopRead) {
        let first = window.first_needed;
        if first >= index || index.saturating_add(SPARE_LEAD) < window.last {
            return;
        }
        if self
            .spare
            .as_ref()
            .is_some_and(|s| s.first == first && s.forward.through == Some(window.last) && s.hardware == self.hardware)
        {
            return;
        }
        let plan = Grid::default().read(None, first);
        let Some(second) = plan.restart else { return };
        let start = Start::At {
            second,
            skip: plan.discard,
            frames: Some(window.last - first + 1),
        };
        self.spare = self.source.open(start, self.hardware).ok().map(|pipe| Spare {
            first,
            hardware: self.hardware,
            forward: Forward {
                pipe,
                through: Some(window.last),
            },
        });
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
