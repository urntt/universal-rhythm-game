//! A bounded queue between the decoding thread and the output device.
//!
//! A revision invalidates both queued blocks and a partially consumed block. All decoder state, allocations,
//! transport changes and time stretching stay on the producer side. The callback applies the latest
//! gains to prepared layers while converting frames to the device format.

mod clock;
mod faders;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use cpal::traits::{DeviceTrait, StreamTrait};
use cpal::{BufferSize, ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use crossbeam_queue::ArrayQueue;
use urg_audio::devices::{BUFFER_FRAMES, ChannelMix, OUTPUT_PAIRS, Profile};

use clock::{Clock, Delivery, History};
use faders::{Faders, Ramps, Snapshot};

use super::mixer::{Layers, Tail};
use super::{Controls, Endpoint, Loading, Mixer, OutputFormats, OutputKey, Plan, StreamFormat, Track, routes};

/// Frames in each block sent by the mixing thread to the output queue.
pub const FRAMES: usize = 256;
const PREFETCH: f64 = 0.050;
const RECOVERY_PREFETCH: f64 = 0.100;
const REFILL: Duration = Duration::from_millis(1);
const STALL_LIMIT: f64 = 3.0;
const XRUN_WINDOW_MS: u64 = 250;
const NO_QUEUE_READING: usize = usize::MAX;

/// Audio delivery stopped or changed route. Pause at the audible position before replacing the stream.
#[derive(Debug, thiserror::Error)]
#[error("audio output interrupted")]
pub struct OutputInterrupted;

/// Observed interruptions to one output stream, grouped by where they were reported.
/// A single stall can affect both counters. Neither measures the duration of the gap.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct UnderrunCounts {
    /// Nonempty callbacks short of prepared audio after playback began.
    pub mixer: u64,
    /// Underrun events reported by the output backend.
    pub backend: u64,
}

impl UnderrunCounts {
    /// Combined incident count used by calibration and the last-playback summary.
    pub fn total(self) -> u64 {
        self.mixer.saturating_add(self.backend)
    }
}

struct Block {
    revision: u64,
    first_time: f64,
    levels: Snapshot,
    samples: [Layers; FRAMES],
    tail: Option<Tail>,
}

impl Block {
    fn frames(&self) -> usize {
        self.tail.as_ref().map_or(FRAMES, |tail| tail.frames)
    }
}

struct Shared {
    queue: ArrayQueue<Block>,
    faders: Faders,
    history: History,
    prefetch: AtomicUsize,
    recovery_limit: usize,
    callback_frames: AtomicUsize,
    callback_latency_ns: AtomicU64,
    last_callback_at: AtomicU64,
    revision: AtomicU64,
    observed: AtomicU64,
    queued_end: AtomicU64,
    end_padding: AtomicUsize,
    ended: AtomicU64,
    delay: AtomicU64,
    through: AtomicU64,
    interrupted_at: AtomicU64,
    priority_limited: AtomicBool,
    startup_issue: AtomicBool,
    preparing_after_xrun: AtomicBool,
    xrun_revision: AtomicU64,
    xrun_queue: AtomicUsize,
    xrun_since_callback: AtomicU64,
    xrun_window_frames: u64,
    xrun_frame: AtomicU64,
    delivered_frames: AtomicU64,
    unstable_revision: AtomicU64,
    mixer_underruns: AtomicU64,
    mixer_padding_frames: AtomicU64,
    backend_underruns: AtomicU64,
}

impl Shared {
    fn new(rate: u32) -> Self {
        let blocks_for = |seconds: f64| (seconds * f64::from(rate) / FRAMES as f64).ceil() as usize;
        let blocks = blocks_for(PREFETCH).max(4);
        // Reserve space for two maximum periods. Only mix ahead that far when the device needs it.
        let capacity = blocks.max(2 * (*BUFFER_FRAMES.end() as usize).div_ceil(FRAMES));
        Self {
            queue: ArrayQueue::new(capacity),
            faders: Faders::default(),
            history: History::default(),
            prefetch: AtomicUsize::new(blocks),
            recovery_limit: blocks_for(RECOVERY_PREFETCH).min(capacity),
            callback_frames: AtomicUsize::new(0),
            callback_latency_ns: AtomicU64::new(0),
            last_callback_at: AtomicU64::new(f64::NAN.to_bits()),
            revision: AtomicU64::new(0),
            observed: AtomicU64::new(0),
            queued_end: AtomicU64::new(0),
            end_padding: AtomicUsize::new(0),
            ended: AtomicU64::new(0),
            delay: AtomicU64::new(0),
            through: AtomicU64::new(0),
            interrupted_at: AtomicU64::new(f64::INFINITY.to_bits()),
            priority_limited: AtomicBool::new(false),
            startup_issue: AtomicBool::new(false),
            preparing_after_xrun: AtomicBool::new(false),
            xrun_revision: AtomicU64::new(0),
            xrun_queue: AtomicUsize::new(NO_QUEUE_READING),
            xrun_since_callback: AtomicU64::new(f64::NAN.to_bits()),
            xrun_window_frames: u64::from(rate) * XRUN_WINDOW_MS / 1_000,
            xrun_frame: AtomicU64::new(0),
            delivered_frames: AtomicU64::new(0),
            unstable_revision: AtomicU64::new(0),
            mixer_underruns: AtomicU64::new(0),
            mixer_padding_frames: AtomicU64::new(0),
            backend_underruns: AtomicU64::new(0),
        }
    }

    fn reserve_period(&self, frames: usize) {
        let blocks = (2 * frames.div_ceil(FRAMES)).min(self.queue.capacity());
        if blocks > self.prefetch.load(Ordering::Relaxed) {
            self.prefetch.fetch_max(blocks, Ordering::Relaxed);
        }
    }

    fn recover_short_period(&self, frames: usize) {
        // Give the producer one more callback of headroom after starvation. Cap the extra
        // lookahead so mix edits stay responsive. Large device periods take precedence.
        let blocks = self.prefetch.load(Ordering::Relaxed);
        if blocks < self.recovery_limit {
            let target = (blocks + frames.div_ceil(FRAMES)).min(self.recovery_limit);
            self.prefetch.fetch_max(target, Ordering::Relaxed);
        }
    }

    fn prefetched(&self) -> bool {
        self.queue.len() >= self.prefetch.load(Ordering::Relaxed)
    }

    fn ready(&self, revision: u64, frames: usize) -> bool {
        // The reader holds the first current block. Only wait at a new transport anchor:
        // once playback begins, late data is an underrun. Never wait for more than the
        // queue can hold, or for a full period when only a short tail remains.
        self.observed.load(Ordering::Acquire) == revision
            || self.queued_end.load(Ordering::Acquire) == revision
            || 1 + self.queue.len() >= frames.div_ceil(FRAMES).min(self.queue.capacity())
    }

    fn current(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn event(&self, kind: ErrorKind, now: f64) {
        match kind {
            ErrorKind::Xrun => {
                // The producer can refill the FIFO before the UI sees the error. Sample it here,
                // without blocking the device thread or including blocks from before a seek.
                let revision = self.current();
                let callback = f64::from_bits(self.last_callback_at.load(Ordering::Relaxed));
                let queued = self.waiting(revision).unwrap_or(NO_QUEUE_READING);
                self.xrun_since_callback
                    .store((now - callback).to_bits(), Ordering::Relaxed);
                self.xrun_queue.store(queued, Ordering::Relaxed);
                self.backend_underruns.fetch_add(1, Ordering::Release);
                // ALSA may spend seconds preparing between two nearly consecutive
                // underruns. Count delivered audio, excluding those wall-clock gaps.
                let frame = self.delivered_frames.load(Ordering::Relaxed);
                let previous = self.xrun_frame.swap(frame, Ordering::Relaxed);
                if self.xrun_revision.swap(revision, Ordering::Relaxed) == revision
                    && revision != 0
                    && frame.wrapping_sub(previous) <= self.xrun_window_frames
                {
                    self.unstable_revision.store(revision, Ordering::Release);
                }
                if cfg!(target_os = "linux") {
                    self.preparing_after_xrun.store(true, Ordering::Release);
                }
            }
            ErrorKind::RealtimeDenied => self.priority_limited.store(true, Ordering::Relaxed),
            // ALSA's PulseAudio plugin can report an I/O error on the first avail_delay polls
            // while connecting. CPAL keeps polling. Give it until the normal startup deadline
            // to deliver frames. Explicit device loss still stops us immediately.
            ErrorKind::BackendError
                if cfg!(target_os = "linux") && self.callback_frames.load(Ordering::Acquire) == 0 =>
            {
                self.startup_issue.store(true, Ordering::Relaxed);
            }
            // CPAL calls ALSA prepare() after an xrun. The same transient polling error can
            // recur until the next callback. Never extend the last delivery's stall deadline.
            ErrorKind::BackendError
                if cfg!(target_os = "linux") && self.preparing_after_xrun.load(Ordering::Acquire) => {}
            _ => {
                // Also stop on transparent reroutes. The new speakers may have different latency and
                // must not receive the old session's audio. Elapsed times are non-negative and bit-ordered.
                self.interrupted_at.fetch_min(now.to_bits(), Ordering::AcqRel);
            }
        }
    }

    fn interrupted_at(&self) -> f64 {
        f64::from_bits(self.interrupted_at.load(Ordering::Acquire))
    }

    fn unstable(&self) -> bool {
        let revision = self.current();
        revision != 0
            && self.unstable_revision.load(Ordering::Acquire) == revision
            && self.ended.load(Ordering::Acquire) != revision
            && !self.interrupted_at().is_finite()
    }

    fn through(&self) -> f64 {
        f64::from_bits(self.through.load(Ordering::Acquire))
    }

    fn check_progress(&self, start: Option<f64>, now: f64) -> Result<(), OutputInterrupted> {
        if self.interrupted_at().is_finite() {
            return Err(OutputInterrupted);
        }
        if let Some(start) = start {
            let expected = self.delay().map_or(start, |lag| self.through() + lag);
            if now > expected + STALL_LIMIT && self.ended.load(Ordering::Acquire) != self.current() {
                return Err(OutputInterrupted);
            }
        }
        Ok(())
    }

    fn delay(&self) -> Option<f64> {
        let current = self.current();
        (current != 0 && self.observed.load(Ordering::Acquire) == current)
            .then(|| f64::from_bits(self.delay.load(Ordering::Relaxed)))
    }

    fn callback_latency(&self) -> Option<Duration> {
        let ns = self.callback_latency_ns.load(Ordering::Relaxed);
        (ns > 0).then(|| Duration::from_nanos(ns))
    }

    fn underruns(&self) -> UnderrunCounts {
        UnderrunCounts {
            mixer: self.mixer_underruns.load(Ordering::Relaxed),
            backend: self.backend_underruns.load(Ordering::Acquire),
        }
    }

    fn queued_frames(&self) -> Option<usize> {
        self.waiting(self.current())
    }

    fn waiting(&self, revision: u64) -> Option<usize> {
        // The FIFO can still contain old blocks just after a seek. Delivery
        // of the new revision proves that the reader has retired all of them.
        if revision == 0 || self.observed.load(Ordering::Acquire) != revision {
            return None;
        }
        let padding = if self.queued_end.load(Ordering::Acquire) == revision {
            self.end_padding.load(Ordering::Relaxed)
        } else {
            0
        };
        // A nonempty queue must contain the last block once it was published.
        // A block that is already in the reader is excluded in its entirety.
        let frames = self.queue.len() * FRAMES;
        (self.current() == revision).then_some(frames.saturating_sub(padding))
    }

    fn last_underrun_queue(&self) -> Option<usize> {
        let frames = self.xrun_queue.load(Ordering::Relaxed);
        (frames != NO_QUEUE_READING).then_some(frames)
    }

    fn last_underrun_callback_gap(&self) -> Option<Duration> {
        let seconds = f64::from_bits(self.xrun_since_callback.load(Ordering::Relaxed));
        // No prior callback or a newer one racing the notification provides no interval.
        Duration::try_from_secs_f64(seconds).ok()
    }
}

// The backend supplies a channel count, not verified speaker positions. Mirror stereo only
// to the pairs the user enabled. Resolve their gains before the first real-time callback.
#[derive(Clone, Copy)]
struct Routing {
    mono: bool,
    levels: [f32; OUTPUT_PAIRS],
}

impl From<ChannelMix> for Routing {
    fn from(value: ChannelMix) -> Self {
        Self {
            mono: value.mono,
            levels: value.pairs.map(|v| f32::from(v) / 100.0),
        }
    }
}

impl Routing {
    fn write<T: SizedSample + FromSample<f32>>(&self, frame: &mut [T], [left, right]: [f32; 2]) {
        let mono = (left + right) * 0.5;
        let (a, b) = if self.mono { (mono, mono) } else { (left, right) };
        for (pair, &gain) in frame.chunks_mut(2).zip(&self.levels) {
            // Reader pre-fills every channel with the sample type's digital silence.
            if gain == 0.0 {
                continue;
            }
            if let [l, r] = pair {
                *l = T::from_sample(a * gain);
                *r = T::from_sample(b * gain);
            } else {
                pair[0] = T::from_sample(mono * gain);
            }
        }
    }
}

struct Reader {
    shared: Arc<Shared>,
    block: Option<Block>,
    levels: Option<(u64, Snapshot)>,
    ramps: Ramps,
    index: usize,
    rate: f64,
    channels: usize,
    routing: Routing,
}

impl Reader {
    fn next(&mut self) -> bool {
        // Re-read after each pop. A new seek may have published its first block during this callback.
        while self
            .block
            .as_ref()
            .is_none_or(|b| self.index == b.frames() || b.revision != self.shared.current())
        {
            self.block = self.shared.queue.pop();
            self.index = 0;
            if self.block.is_none() {
                return false;
            }
        }
        true
    }

    fn callback<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], now: f64, lead: Duration) {
        // Backends can report equal or reversed timestamps. A zero lead means
        // there is no useful prediction, even if an older callback had one.
        if !data.is_empty() {
            self.shared.last_callback_at.store(now.to_bits(), Ordering::Relaxed);
            let ns = u64::try_from(lead.as_nanos()).unwrap_or_default();
            self.shared.callback_latency_ns.store(ns, Ordering::Relaxed);
        }
        self.fill(data, now + lead.as_secs_f64());
    }

    fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], playback: f64) {
        data.fill(T::EQUILIBRIUM);
        let mut written = 0;
        let mut delivered: Option<Delivery> = None;
        let mut levels = Snapshot::default();
        let total = data.len() / self.channels;
        if total > 0 {
            if cfg!(target_os = "linux") {
                self.shared.preparing_after_xrun.store(false, Ordering::Release);
            }
            self.shared.callback_frames.store(total, Ordering::Release);
            self.shared.reserve_period(total);
        }
        while written < total && !self.shared.interrupted_at().is_finite() {
            if !self.next() {
                let current = self.shared.current();
                if self.shared.ended.load(Ordering::Acquire) != current
                    && (delivered.is_some_and(|span| span.revision == current) || self.shared.delay().is_some())
                {
                    // Data is already filled with equilibrium. Only the unfilled tail
                    // represents mixer starvation, independent of the channel count.
                    self.shared
                        .mixer_padding_frames
                        .fetch_add((total - written) as u64, Ordering::Relaxed);
                    self.shared.mixer_underruns.fetch_add(1, Ordering::Relaxed);
                    self.shared.recover_short_period(total);
                }
                break;
            }
            let Some(block) = self.block.as_ref() else { break };
            let revision = block.revision;
            let mut first_block = false;
            if delivered.is_none_or(|span| span.revision != revision) {
                if !self.shared.ready(revision, total - written) {
                    break;
                }
                // Sample all three faders together, once per period or seek. A new plan
                // publishes its levels before its first block is available.
                levels = self.shared.faders.read().unwrap_or(match self.levels {
                    Some((last, levels)) if last == revision => levels,
                    _ => block.levels,
                });
                if self.shared.current() != revision {
                    continue;
                }
                first_block = self.levels.is_none_or(|(last, _)| last != revision);
                self.levels = Some((revision, levels));
            }
            self.ramps.prepare(levels, block.levels, first_block);
            // Timestamps describe the first device frame. A seek may start the new revision
            // inside the callback, and a callback can pick up a partially consumed mixer block.
            let first = block.first_time + self.index as f64 / self.rate;
            let wall = playback + written as f64 / self.rate;
            let count = (block.frames() - self.index).min(total - written);
            let destination = &mut data[written * self.channels..(written + count) * self.channels];
            let frames = &block.samples[self.index..self.index + count];
            for (frame, layers) in destination.chunks_exact_mut(self.channels).zip(frames) {
                self.routing.write(frame, layers.mix(self.ramps.advance()));
            }
            written += count;
            self.index += count;
            let through = if let Some(tail) = &block.tail
                && self.index == tail.frames
            {
                self.shared.ended.store(revision, Ordering::Release);
                tail.through
            } else {
                block.first_time + self.index as f64 / self.rate
            };
            match &mut delivered {
                Some(span) if span.revision == revision => span.through = through,
                _ => {
                    delivered = Some(Delivery {
                        revision,
                        first,
                        through,
                        delay: (wall - first).max(0.0),
                    })
                }
            }
        }
        if let Some(period) = delivered {
            if self.shared.interrupted_at().is_finite() {
                data.fill(T::EQUILIBRIUM);
                return;
            }
            // Unlike the transport's absolute timestamps this counter can span an
            // underrun that happened before the first sample of the revision.
            self.shared
                .delivered_frames
                .fetch_add(written as u64, Ordering::Relaxed);
            self.shared.history.record(period);
            self.shared.delay.store(period.delay.to_bits(), Ordering::Relaxed);
            self.shared.through.store(period.through.to_bits(), Ordering::Release);
            self.shared.observed.store(period.revision, Ordering::Release);
        }
    }
}

enum Change {
    Mix {
        revision: u64,
        plan: Plan,
        // None keeps both the transport anchor and the audio already queued for this revision.
        restart: Option<f64>,
    },
    StreamLoading(Loading),
}

fn produce(mut mixer: Mixer, changes: Receiver<Change>, shared: Arc<Shared>) -> Result<Option<Track>> {
    let mut revision = 0;
    let mut levels = Snapshot::default();
    loop {
        let change = if mixer.next_time().is_none() {
            let Ok(change) = changes.recv() else { break };
            Some(change)
        } else if shared.prefetched() {
            match changes.recv_timeout(REFILL) {
                Ok(change) => Some(change),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => break,
            }
        } else {
            match changes.try_recv() {
                Ok(change) => Some(change),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => break,
            }
        };
        match change {
            Some(Change::StreamLoading(loading)) => {
                // This setting belongs to the track, even across a pending seek or device retry.
                mixer.update_stream_loading(loading);
                continue;
            }
            Some(Change::Mix {
                revision: requested,
                plan,
                restart,
            }) => {
                if shared.current() != requested {
                    continue;
                }
                let controls = plan.controls();
                if let Some(now) = restart {
                    revision = requested;
                    while shared.queue.pop().is_some() {}
                    mixer.apply(plan, now)?;
                } else {
                    mixer.update_mix(plan)?;
                }
                levels = shared.faders.publish(controls);
                if restart.is_none() {
                    // The queue might still be full, or playback may have just ended.
                    continue;
                }
            }
            None => {}
        }
        if let Some(first_time) = mixer.next_time() {
            let mut block = Block {
                revision,
                first_time,
                levels,
                samples: [Layers::default(); FRAMES],
                tail: None,
            };
            block.tail = mixer.render_layers(&mut block.samples)?;
            if shared.current() == revision {
                let padding = block.tail.as_ref().map(|tail| FRAMES - tail.frames);
                // Only this thread pushes and it checked for a free slot before rendering.
                ensure!(
                    shared.queue.push(block).is_ok(),
                    "audio producer exceeded the queue capacity"
                );
                if let Some(padding) = padding {
                    shared.end_padding.store(padding, Ordering::Relaxed);
                    shared.queued_end.store(revision, Ordering::Release);
                }
            }
        }
    }
    Ok(mixer.into_track())
}

/// One host selection, shared by the resume decision and any resulting stream open.
/// Resolve anew for each explicit play. Holding this value does not track later host changes.
pub struct OutputRoute {
    endpoint: Endpoint,
    device: cpal::Device,
}

impl OutputRoute {
    /// Select a pinned device, the system default or the first available fallback.
    /// May block on host enumeration. Does not open an audio stream.
    ///
    /// # Errors
    ///
    /// Fails if no output is available or host enumeration fails without a default.
    pub fn resolve(preferred: Option<OutputKey>) -> Result<Self> {
        let (endpoint, device) = routes::resolve(preferred)?;
        Ok(Self { endpoint, device })
    }

    /// Actual selection, including any fallback. An unidentified output cannot be matched for reuse.
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Start the selected endpoint in silence and negotiate a supported format.
    ///
    /// # Errors
    ///
    /// Returns a profile, format, stream or worker error if playback cannot be prepared.
    pub fn open(self, origin: Instant, track: Option<Track>, profile: Profile) -> Result<Output> {
        let Self { endpoint, device } = self;
        let profile = profile.check()?;
        let formats = OutputFormats::for_playback(&device, profile)?;
        let ((stream, shared), format) = formats.open(profile, |config, sample_format| {
            start_stream(&device, config, sample_format, origin, profile.channels)
        })?;
        let mixer = Mixer::new(track, format.sample_rate)?;
        let (fail, errors) = channel();
        let (sender, changes) = channel();
        let queue = shared.clone();
        let worker =
            thread::Builder::new()
                .name("urg-mixer".into())
                .spawn(move || match produce(mixer, changes, queue) {
                    Ok(track) => track,
                    Err(error) => {
                        let _ = fail.send(error);
                        None
                    }
                })?;
        Ok(Output {
            _stream: stream,
            endpoint,
            origin,
            sender: Some(sender),
            worker: Some(worker),
            errors,
            shared,
            clock: Clock::default(),
            format,
            channels: profile.channels,
            output_channels: formats.output_channels(),
            short_preset: profile.is_low_latency && profile.buffer_frames.is_none() && format.buffer_frames.is_some(),
        })
    }
}

/// The audio output for one song. Use the same monotonic origin as the player's transport.
pub struct Output {
    _stream: cpal::Stream,
    endpoint: Endpoint,
    origin: Instant,
    worker: Option<JoinHandle<Option<Track>>>,
    sender: Option<Sender<Change>>,
    errors: Receiver<anyhow::Error>,
    shared: Arc<Shared>,
    clock: Clock,
    format: StreamFormat,
    channels: ChannelMix,
    output_channels: u16,
    short_preset: bool,
}

impl Output {
    /// Start the system output in silence. Playback begins only after [`Self::apply`].
    ///
    /// # Errors
    ///
    /// Reports unavailable devices, a format the mixer cannot support, or failure to start the worker.
    pub fn open(origin: Instant, track: Option<Track>) -> Result<Self> {
        Self::open_on(origin, track, None)
    }

    /// Open a pinned endpoint when connected, falling back to the default or first available output.
    /// Check [`Self::endpoint`] before starting playback or calibration.
    ///
    /// # Errors
    ///
    /// Reports unavailable devices, a format the mixer cannot support, or failure to start the worker.
    pub fn open_on(origin: Instant, track: Option<Track>, preferred: Option<OutputKey>) -> Result<Self> {
        Self::open_with_profile(origin, track, preferred, |_| Ok(Profile::default()))
    }

    /// Resolve the endpoint before looking up its sample rate, buffer and output channel preferences.
    /// The closure can reject a substitute before a stream is opened. Check [`Self::format`] for
    /// fallback. Apply mix and offset settings separately with [`Plan::set_output_profile`].
    ///
    /// # Errors
    ///
    /// Reports endpoint, profile, stream and worker failures. Rejected formats are retried
    /// with device defaults on the same endpoint.
    pub fn open_with_profile(
        origin: Instant,
        track: Option<Track>,
        preferred: Option<OutputKey>,
        profile_for: impl FnOnce(&Endpoint) -> Result<Profile>,
    ) -> Result<Self> {
        let route = OutputRoute::resolve(preferred)?;
        let profile = profile_for(route.endpoint())?;
        route.open(origin, track, profile)
    }

    /// Actual output selected at stream creation. Its key may differ from an unplugged preference.
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// Whether the automatic low-latency request has repeatedly underrun on this
    /// playback revision. Calibration must reject the trial instead of changing format.
    pub fn needs_default_buffer(&self) -> bool {
        self.short_preset && self.clock.start.is_some() && self.shared.unstable()
    }

    /// Reopen the same device in silence without a fixed period. Preserve the audible
    /// position before calling and apply a rebased plan once the new stream is ready.
    ///
    /// # Errors
    ///
    /// Fails if the old stream is lost, its identity is unknown, or the same endpoint
    /// cannot be reopened. A substitute device must never receive an automatic retry.
    pub fn retry_default_buffer(self, track: Option<Track>) -> Result<Self> {
        self.check()?;
        self.reopen(track)
    }

    /// Retry with the default buffer, moving the current source and its decoded
    /// samples to the new mixer. Apply a new plan at the last audible position.
    ///
    /// # Errors
    ///
    /// Fails on mixer errors, output loss or failure to reopen the same endpoint.
    pub fn retry_current_track(mut self) -> Result<Self> {
        let track = self.finish_track()?;
        self.reopen(track)
    }

    /// Close this device and recover the music cursor for a later, explicit play.
    /// No queued output, gains, voice state or hardware timestamps are retained.
    ///
    /// # Errors
    ///
    /// Returns a device or decoding failure instead of handing back a broken cursor.
    pub fn into_track(mut self) -> Result<Option<Track>> {
        self.finish_track()
    }

    fn finish_track(&mut self) -> Result<Option<Track>> {
        self.check()?;
        let track = self.stop_mixer().map_err(|_| anyhow!("audio mixer stopped"))?;
        // A source read or a route change can fail while the worker finishes
        // the block it was already decoding. Never resume without that source.
        if let Ok(error) = self.errors.try_recv() {
            return Err(error);
        }
        if self.shared.interrupted_at().is_finite() {
            return Err(OutputInterrupted.into());
        }
        Ok(track)
    }

    fn reopen(self, track: Option<Track>) -> Result<Self> {
        let key = self.endpoint.key.context(OutputInterrupted)?;
        let rate = self.format.sample_rate;
        let channels = self.channels;
        let origin = self.origin;
        drop(self);
        Self::open_with_profile(origin, track, Some(key), |endpoint| {
            ensure!(endpoint.key == Some(key), OutputInterrupted);
            Ok(Profile {
                sample_rate: Some(rate),
                channels,
                ..Profile::default()
            })
        })
    }

    /// Invalidate all queued samples and continue with the new playback plan.
    ///
    /// # Errors
    ///
    /// Reports device failures and a disconnected mixer.
    pub fn apply(&mut self, plan: Plan, now: f64) -> Result<()> {
        self.check()?;
        let revision = self.shared.revision.fetch_add(1, Ordering::AcqRel) + 1;
        self.clock = Clock::new(plan.active(now).then_some(now));
        self.send(Change::Mix {
            revision,
            plan,
            restart: Some(now),
        })
    }

    /// Smooth accepted gain changes over two milliseconds from the next callback without resetting the clock.
    /// Previously muted layers, new cues and pitch changes take effect as new blocks are prepared.
    /// Playback timing, rate, loops and seeks are only changed by [`Self::apply`].
    ///
    /// # Errors
    ///
    /// Reports device failures and a disconnected mixer.
    pub fn update_mix(&self, plan: Plan) -> Result<()> {
        self.check()?;
        self.send(Change::Mix {
            revision: self.shared.current(),
            plan,
            restart: None,
        })
    }

    /// Update loop retention on the current streaming cursor, including while paused.
    /// A change requiring a different chunk cache or preload still needs a new track.
    /// This leaves queued audio, the transport clock and the device untouched.
    ///
    /// # Errors
    ///
    /// Reports device failures and a disconnected mixer.
    pub fn update_stream_loading(&self, loading: Loading) -> Result<()> {
        self.check()?;
        self.send(Change::StreamLoading(loading))
    }

    fn send(&self, change: Change) -> Result<()> {
        self.sender
            .as_ref()
            .context("audio output closed")?
            .send(change)
            .map_err(|_| anyhow!("audio mixer stopped"))
    }

    /// Check for errors reported asynchronously by the device or decoder.
    ///
    /// # Errors
    ///
    /// Returns [`OutputInterrupted`] when a device changes or stops delivering samples.
    /// Other failures may be recovered by continuing in silent preview mode.
    pub fn check(&self) -> Result<()> {
        self.shared
            .check_progress(self.clock.start, self.origin.elapsed().as_secs_f64())?;
        if let Ok(error) = self.errors.try_recv() {
            return Err(error);
        }
        ensure!(
            self.worker.as_ref().is_some_and(|worker| !worker.is_finished()),
            "audio mixer stopped"
        );
        Ok(())
    }

    /// Estimate the monotonic time of the audible sample. Pass the current time since the
    /// transport origin. A later device period cannot rewind this clock. Starting a new plan
    /// with [`Self::apply`] resets the clock and discards old delivery timestamps.
    pub fn audible_time(&self, now: f64) -> f64 {
        self.clock.at(&self.shared, now)
    }

    /// Estimated transport time when the device is delivering a submitted period.
    ///
    /// Unlike [Self::audible_time], this excludes startup, underrun gaps and the frozen cursor
    /// after interruption. The submitted period can itself contain silent music or only cues.
    pub fn delivered_time(&self, now: f64) -> Option<f64> {
        self.clock.delivered_at(&self.shared, now)
    }

    /// Offset in seconds from the active transport timeline to estimated delivery.
    /// Includes startup, clock drift and gaps since the last restart. Use
    /// [`Self::callback_latency`] for the backend's current output estimate.
    pub fn delay(&self) -> Option<f64> {
        self.shared.delay()
    }

    /// Predicted delay from the latest nonempty callback to playback of its first frame.
    /// Returns `None` before the first callback or without a positive timestamp difference.
    /// This excludes mixing and cannot measure the end-to-end delay at the listener.
    pub fn callback_latency(&self) -> Option<Duration> {
        self.shared.callback_latency()
    }

    /// Cumulative backend underrun reports and callbacks short of prepared samples on this stream.
    pub fn underruns(&self) -> u64 {
        self.underrun_counts().total()
    }

    /// Read the source counters without blocking the callback. Each can advance independently.
    /// A seek retains both counts. Opening a new output resets them.
    pub fn underrun_counts(&self) -> UnderrunCounts {
        self.shared.underruns()
    }

    /// Output frames padded with silence when the mixer fell behind during this stream.
    ///
    /// Counts the unwritten part of each mixer underrun, once per frame regardless of channel count.
    /// Excludes startup, seek and end padding. A backend underrun alone cannot tell us how many frames were lost.
    pub fn mixer_padding_frames(&self) -> u64 {
        self.shared.mixer_padding_frames.load(Ordering::Relaxed)
    }

    /// Whether the audio thread was denied real-time scheduling but can still play.
    pub fn priority_limited(&self) -> bool {
        self.shared.priority_limited.load(Ordering::Relaxed)
    }

    /// Whether callbacks started despite a transient backend error during startup.
    pub fn recovered_startup(&self) -> bool {
        self.shared.startup_issue.load(Ordering::Relaxed) && self.callback_frames().is_some()
    }

    /// Actual sample rate requested from the system device.
    pub fn rate(&self) -> u32 {
        self.format.sample_rate
    }

    /// Numbered output gains and mono setting installed in the callback for this stream.
    pub fn channel_mix(&self) -> ChannelMix {
        self.channels
    }

    /// Whether the active stream has at least one output channel set above zero.
    pub fn has_enabled_channels(&self) -> bool {
        self.channels.is_enabled_on(self.output_channels)
    }

    /// Rate and optional fixed period accepted at stream creation.
    pub fn format(&self) -> StreamFormat {
        self.format
    }

    /// Frames in the most recent nonempty callback, independent of any fixed period request.
    pub fn callback_frames(&self) -> Option<usize> {
        let frames = self.shared.callback_frames.load(Ordering::Relaxed);
        (frames > 0).then_some(frames)
    }

    /// Snapshot of mixed frames waiting for the device, excluding end padding,
    /// the block held by the callback and any device-side buffering.
    /// Returns `None` until the first delivery after starting or seeking.
    pub fn queued_frames(&self) -> Option<usize> {
        self.shared.queued_frames()
    }

    /// Mixed frames queued when the backend last reported an underrun on this stream.
    /// This is a snapshot at notification time, not a measurement of the device buffer.
    /// Returns `None` if no report arrived or the latest one had no reliable queue reading.
    pub fn last_underrun_queue(&self) -> Option<usize> {
        self.shared.last_underrun_queue()
    }

    /// Elapsed time from the most recent nonempty callback to the last backend
    /// underrun notification on this stream. This does not measure audible silence.
    /// Returns `None` when either timestamp is missing or their order is unknown.
    pub fn last_underrun_callback_gap(&self) -> Option<Duration> {
        self.shared.last_underrun_callback_gap()
    }

    fn stop_mixer(&mut self) -> thread::Result<Option<Track>> {
        let Some(worker) = self.worker.take() else {
            return Ok(None);
        };
        self.shared.revision.fetch_add(1, Ordering::AcqRel);
        drop(self.sender.take());
        worker.join()
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        if self.stop_mixer().is_err() {
            eprintln!("The audio worker terminated unexpectedly.");
        }
    }
}

fn start_stream(
    device: &cpal::Device,
    config: StreamConfig,
    sample_format: SampleFormat,
    origin: Instant,
    channels: ChannelMix,
) -> Result<(cpal::Stream, Arc<Shared>)> {
    let rate = config.sample_rate;
    let shared = Arc::new(Shared::new(rate));
    let reader = Reader {
        shared: shared.clone(),
        block: None,
        levels: None,
        ramps: Ramps::new(rate),
        index: 0,
        rate: f64::from(rate),
        channels: usize::from(config.channels),
        routing: channels.into(),
    };
    macro_rules! stream {
        ($sample:ty) => {
            stream::<$sample>(device, config, reader, origin)?
        };
    }
    let stream = match sample_format {
        SampleFormat::I8 => stream!(i8),
        SampleFormat::I16 => stream!(i16),
        SampleFormat::I24 => stream!(cpal::I24),
        SampleFormat::I32 => stream!(i32),
        SampleFormat::I64 => stream!(i64),
        SampleFormat::U8 => stream!(u8),
        SampleFormat::U16 => stream!(u16),
        SampleFormat::U24 => stream!(cpal::U24),
        SampleFormat::U32 => stream!(u32),
        SampleFormat::U64 => stream!(u64),
        SampleFormat::F32 => stream!(f32),
        SampleFormat::F64 => stream!(f64),
        other => bail!("unsupported device sample format {other}"),
    };
    // A backend may not expose the negotiated period. The real callback updates the estimate.
    if let Ok(frames) = stream.buffer_size() {
        shared.reserve_period(frames as usize);
    } else if let BufferSize::Fixed(frames) = config.buffer_size {
        shared.reserve_period(frames as usize);
    }
    stream.play()?;
    Ok((stream, shared))
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut reader: Reader,
    origin: Instant,
) -> Result<cpal::Stream> {
    let diagnostics = reader.shared.clone();
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], info| {
            let timestamp = info.timestamp();
            let lead = timestamp.playback.duration_since(timestamp.callback);
            reader.callback(data, origin.elapsed().as_secs_f64(), lead);
        },
        move |error| diagnostics.event(error.kind(), origin.elapsed().as_secs_f64()),
        None,
    )?)
}

#[cfg(test)]
mod tests {
    mod levels;

    use super::*;
    use crate::Player;
    use cpal::Sample;
    use urg_audio::stretch::Stereo;

    fn reader(channels: usize) -> Reader {
        reader_at(channels, 8192)
    }

    fn reader_at(channels: usize, rate: u32) -> Reader {
        let shared = Arc::new(Shared::new(rate));
        shared.revision.store(1, Ordering::Release);
        Reader {
            shared,
            block: None,
            levels: None,
            ramps: Ramps::new(rate),
            index: 0,
            rate: f64::from(rate),
            channels,
            routing: ChannelMix::default().into(),
        }
    }

    fn push(shared: &Shared, revision: u64, first_time: f64, frame: Stereo) {
        assert!(
            shared
                .queue
                .push(Block {
                    revision,
                    first_time,
                    levels: Snapshot {
                        controls: Controls {
                            music: 1.0,
                            ..Default::default()
                        },
                        ..Default::default()
                    },
                    samples: [Layers {
                        music: frame,
                        ..Default::default()
                    }; FRAMES],
                    tail: None,
                })
                .is_ok()
        );
    }

    #[test]
    fn queue_reading_waits_for_delivery_and_only_counts_whole_blocks_after_a_seek() {
        let mut reader = reader(1);
        let shared = &reader.shared.clone();
        let mut samples = [0.0f32; 32];
        for i in 0..3 {
            push(shared, 1, f64::from(i) / 32.0, [-0.5; 2]);
        }
        assert_eq!(shared.queued_frames(), None);
        reader.fill(&mut samples, 0.125);
        assert_eq!(shared.queued_frames(), Some(2 * FRAMES));
        shared.revision.store(2, Ordering::Release);
        assert_eq!(shared.queued_frames(), None);
        push(shared, 2, 1.0, [0.75; 2]);
        assert_eq!(shared.queued_frames(), None);
        reader.fill(&mut samples, 1.5);
        assert_eq!(shared.queued_frames(), Some(0));
        assert_eq!(samples, [0.75; 32]);
        push(shared, 2, 1.03125, [0.75; 2]);
        assert_eq!(shared.queued_frames(), Some(FRAMES));
    }

    #[test]
    fn a_prefetched_mix_does_not_fill_a_gap_between_actual_callback_periods() {
        let mut reader = reader(1);
        let shared = reader.shared.clone();
        let clock = Clock::new(Some(0.0));
        let mut samples = [0.0_f32; 32];
        for i in 0..3 {
            push(&shared, 1, f64::from(i) / 32.0, [-0.5; 2]);
        }
        reader.fill(&mut samples, 0.125);
        reader.fill(&mut samples, 0.25);
        assert_eq!(shared.queued_frames(), Some(2 * FRAMES));
        assert_eq!(clock.delivered_at(&shared, 0.125), Some(0.0));
        assert_eq!(clock.delivered_at(&shared, 0.1875), None);
        assert_eq!(clock.at(&shared, 0.1875), 32.0 / reader.rate);
        assert_eq!(clock.delivered_at(&shared, 0.25), Some(32.0 / reader.rate));
    }

    #[test]
    fn a_device_underrun_dates_the_most_recent_nonempty_callback() {
        let mut reader = reader(1);
        let shared = reader.shared.clone();
        let mut data = [0.0_f32; FRAMES];
        let lead = Duration::from_millis(25);
        assert_eq!(shared.last_underrun_callback_gap(), None);
        shared.event(ErrorKind::Xrun, 0.75);
        assert_eq!(shared.last_underrun_callback_gap(), None);

        // Measure from the call, not the predicted presentation time. Ignore
        // empty callbacks and leave the reading intact on the next delivery.
        reader.callback(&mut data, 1.0, lead);
        reader.callback::<f32>(&mut [], 1.012, lead);
        shared.event(ErrorKind::Xrun, 1.016);
        reader.callback(&mut data, 1.100, lead);
        shared.event(ErrorKind::RealtimeDenied, 1.125);
        assert_eq!(shared.last_underrun_callback_gap(), Some(Duration::from_millis(16)));
        shared.revision.store(2, Ordering::Release);
        assert_eq!(shared.last_underrun_callback_gap(), Some(Duration::from_millis(16)));
        shared.event(ErrorKind::Xrun, 1.150);
        assert_eq!(shared.last_underrun_callback_gap(), Some(Duration::from_millis(50)));
        assert_eq!(shared.last_underrun_queue(), None);
        assert_eq!(Shared::new(48_000).last_underrun_callback_gap(), None);
    }

    #[test]
    fn a_concurrent_callback_cannot_give_a_negative_underrun_interval() {
        let mut reader = reader(1);
        reader.callback(&mut [0.0_f32; FRAMES], 0.0, Duration::ZERO);
        reader.shared.event(ErrorKind::Xrun, 0.0);
        assert_eq!(reader.shared.last_underrun_callback_gap(), Some(Duration::ZERO));
        reader.callback(&mut [0.0_f32; FRAMES], 1.0, Duration::ZERO);
        reader.shared.event(ErrorKind::Xrun, 0.999);
        assert_eq!(reader.shared.last_underrun_callback_gap(), None);
        reader.shared.event(ErrorKind::Xrun, f64::NAN);
        assert_eq!(reader.shared.last_underrun_callback_gap(), None);
    }

    #[test]
    fn a_device_underrun_remembers_the_queue_at_notification_even_after_refill() {
        let mut reader = reader(1);
        let shared = reader.shared.clone();
        assert_eq!(shared.last_underrun_queue(), None);
        push(&shared, 1, 1.0, [0.5; 2]);
        push(&shared, 1, 1.25, [0.5; 2]);
        shared.event(ErrorKind::Xrun, 0.99);
        assert_eq!(shared.last_underrun_queue(), None);
        let mut samples = [0.0f32; FRAMES];
        reader.fill(&mut samples, 1.0);
        shared.event(ErrorKind::Xrun, 1.1);
        reader.fill(&mut samples, 1.25);
        assert_eq!(shared.queued_frames(), Some(0));
        assert_eq!(shared.last_underrun_queue(), Some(FRAMES));
        shared.event(ErrorKind::Xrun, 1.5);
        push(&shared, 1, 1.5, [0.5; 2]);
        assert_eq!(shared.queued_frames(), Some(FRAMES));
        assert_eq!(shared.last_underrun_queue(), Some(0));
        shared.revision.store(2, Ordering::Release);
        assert_eq!(shared.waiting(1), None);
        assert_eq!(shared.last_underrun_queue(), Some(0));
        shared.event(ErrorKind::Xrun, 2.0);
        assert_eq!(shared.last_underrun_queue(), None);
        assert_eq!(shared.underruns().backend, 4);
    }

    #[test]
    fn distinguish_an_empty_mixer_from_device_underruns_across_restarts() {
        let mut reader = reader(1);
        let shared = reader.shared.clone();
        let mut samples = [0.0f32; FRAMES];
        reader.fill(&mut samples, 1.0);
        assert_eq!(shared.underruns(), UnderrunCounts::default());

        push(&shared, 1, 1.0, [0.5; 2]);
        reader.fill(&mut samples, 1.125);
        reader.fill(&mut samples, 1.25);
        assert_eq!(shared.underruns(), UnderrunCounts { mixer: 1, backend: 0 });
        shared.event(ErrorKind::Xrun, 1.3);
        assert_eq!(shared.underruns(), UnderrunCounts { mixer: 1, backend: 1 });
        assert!(!shared.unstable());

        shared.revision.store(2, Ordering::Release);
        reader.fill(&mut samples, 1.5);
        shared.event(ErrorKind::Xrun, 1.6);
        assert!(!shared.unstable());
        shared.event(ErrorKind::Xrun, 1.7);
        assert!(shared.unstable());
        assert_eq!(shared.underruns(), UnderrunCounts { mixer: 1, backend: 3 });
        assert_eq!(shared.underruns().total(), 4);
    }

    #[test]
    fn mixer_padding_counts_only_missing_frames_after_each_start() {
        let mut output = reader(6);
        let shared = output.shared.clone();
        let missing = || shared.mixer_padding_frames.load(Ordering::Relaxed);
        let mut data = [0.0f32; 6 * FRAMES];
        output.fill(&mut data, 1.0);
        shared.event(ErrorKind::Xrun, 1.1);
        assert_eq!(missing(), 0);

        push(&shared, 1, 1.0, [0.5; 2]);
        output.fill(&mut data[..6 * 3], 1.2);
        output.fill(&mut data, 1.3);
        assert_eq!(missing(), 3);
        assert_eq!(data[data.len() - 18..], [0.0; 18]);
        output.fill(&mut data, 1.4);
        let absent = 3 + FRAMES as u64;
        assert_eq!(missing(), absent);

        shared.revision.store(2, Ordering::Release);
        output.fill(&mut data, 1.5);
        push(&shared, 2, 1.5, [0.0; 2]);
        output.fill(&mut data, 1.6);
        assert_eq!(missing(), absent);
        output.fill(&mut data[..6], 1.7);
        assert_eq!(missing(), absent + 1);
        shared.ended.store(2, Ordering::Release);
        output.fill(&mut data, 1.8);
        assert_eq!(missing(), absent + 1);
        assert_eq!(shared.underruns(), UnderrunCounts { mixer: 3, backend: 1 });
    }

    #[test]
    fn device_latency_excludes_silence_before_the_latest_callback() {
        let mut reader = reader(1);
        let shared = reader.shared.clone();
        let mut data = [0.0f32; FRAMES];
        let clock = Clock::new(Some(1.0));
        let duration = FRAMES as f64 / reader.rate;
        let lead = Duration::from_micros(15_625);
        assert_eq!(shared.callback_latency(), None);
        push(&shared, 1, 1.0, [0.25; 2]);
        reader.callback(&mut data, 1.0, lead);
        assert_eq!(shared.callback_latency(), Some(lead));
        reader.callback(&mut data, 1.0 + duration, lead);
        assert_eq!(shared.underruns().total(), 1);
        push(&shared, 1, 1.0 + duration, [0.5; 2]);
        reader.callback(&mut data, 1.25, lead);
        assert_eq!(clock.at(&shared, 1.25), 1.0 + duration);
        assert_eq!(shared.delay(), Some(0.234375));
        assert_eq!(shared.callback_latency(), Some(lead));
        assert_eq!(
            clock.at(&shared, 1.25 + lead.as_secs_f64() + duration),
            1.0 + 2.0 * duration
        );

        reader.callback(&mut data, 1.3, Duration::from_millis(8));
        reader.callback(&mut data[..0], 1.4, lead);
        assert_eq!(shared.callback_latency(), Some(Duration::from_millis(8)));
        reader.callback(&mut data, 1.5, Duration::ZERO);
        assert_eq!(shared.callback_latency(), None);
    }

    #[test]
    fn a_large_device_period_can_be_filled_from_the_prepared_queue() {
        let mut reader = reader(2);
        let period = 4096;
        let mut output = vec![0.0f32; 2 * period];
        // A silent startup callback reports the period before playback starts.
        reader.fill(&mut output, 0.0);
        while !reader.shared.prefetched() {
            let i = reader.shared.queue.len();
            push(&reader.shared, 1, i as f64 * FRAMES as f64 / reader.rate, [0.25, -0.25]);
        }
        assert_eq!(reader.shared.queue.len(), 2 * period / FRAMES);
        reader.fill(&mut output, 0.5);
        assert!(output.as_chunks::<2>().0.iter().all(|pair| *pair == [0.25, -0.25]));
        assert_eq!(reader.shared.underruns().total(), 0);
        assert_eq!(reader.shared.through(), 0.5);
    }

    #[test]
    fn a_new_plan_waits_for_its_first_whole_device_period_before_playing() {
        let mut reader = reader(1);
        let shared = reader.shared.clone();
        let mut buffer = [0.5f32; 4 * FRAMES];
        for revision in 1..=2 {
            shared.revision.store(revision, Ordering::Release);
            let start = revision as f64;
            let clock = Clock::new(Some(start));
            for i in 0..4 {
                let first = start + i as f64 * FRAMES as f64 / reader.rate;
                push(&shared, revision, first, [0.25, 0.25]);
                reader.fill(&mut buffer, start + i as f64 * 0.125);
                if i != 3 {
                    assert!(buffer.iter().all(|&s| s == 0.0));
                    assert_eq!(shared.delay(), None);
                    assert_eq!(clock.at(&shared, start + 0.375), start);
                }
            }
            assert!(buffer.iter().all(|&s| s == 0.25));
            assert_eq!(shared.delay(), Some(0.375));
            assert_eq!(clock.at(&shared, start + 0.5), start + 0.125);
            assert_eq!(shared.underruns().total(), 0);
        }
    }

    fn queue_tail(reader: &Reader, mixer: Mixer, plan: Plan, start: f64) -> Result<()> {
        let shared = reader.shared.clone();
        let revision = shared.current();
        let (tx, rx) = channel();
        tx.send(Change::Mix {
            revision,
            plan,
            restart: Some(start),
        })?;
        let worker = thread::spawn(move || produce(mixer, rx, shared));
        let shared = &reader.shared;
        let deadline = Instant::now() + Duration::from_secs(5);
        while shared.queued_end.load(Ordering::Acquire) != revision
            && Instant::now() < deadline
            && !worker.is_finished()
        {
            thread::yield_now();
        }
        drop(tx);
        worker.join().expect("mixer joined")?;
        assert_eq!(shared.queued_end.load(Ordering::Acquire), revision);
        Ok(())
    }

    #[test]
    fn a_seek_with_less_than_a_period_left_delivers_the_short_tail() -> Result<()> {
        let mut reader = reader(1);
        let start = crate::calibration::pattern().duration - 1.5 * FRAMES as f64 / reader.rate;
        queue_tail(&reader, Mixer::new(None, 8192)?, Plan::calibration(0.0, 0.0)?, start)?;
        assert_eq!(reader.shared.queue.len(), 2);
        assert_eq!(reader.shared.ended.load(Ordering::Acquire), 0);
        reader.fill(&mut [0.0f32; FRAMES * 4], start + 0.125);
        assert_eq!(reader.shared.ended.load(Ordering::Acquire), 1);
        assert_eq!(reader.shared.underruns().total(), 0);
        assert_eq!(reader.shared.delay(), Some(0.125));
        assert!(reader.shared.check_progress(Some(start), start + 5.0).is_ok());
        Ok(())
    }

    #[test]
    fn seeking_away_from_a_short_tail_discards_its_padding_and_delivery_time() -> Result<()> {
        let mut reader = reader(1);
        let shared = reader.shared.clone();
        let start = crate::calibration::pattern().duration - 1.5 * FRAMES as f64 / reader.rate;
        queue_tail(&reader, Mixer::new(None, 8192)?, Plan::calibration(0.0, 0.0)?, start)?;
        reader.fill(&mut [0.0_f32; FRAMES], start);
        shared.event(ErrorKind::Xrun, start + 0.01);
        assert_eq!(shared.last_underrun_queue(), Some(FRAMES / 2));
        // The reader has already started delivering the short final block.
        reader.fill(&mut [0.0_f32; FRAMES / 4], start + FRAMES as f64 / reader.rate);
        assert_eq!(shared.ended.load(Ordering::Acquire), 0);
        shared.revision.store(2, Ordering::Release);
        shared.faders.publish(Controls {
            music: 1.0,
            ..Default::default()
        });
        for i in 0..2 {
            push(&shared, 2, 10.0 + f64::from(i) * FRAMES as f64 / reader.rate, [0.5; 2]);
        }
        assert_eq!(shared.queued_frames(), None);
        let mut resumed = [0.0_f32; 32];
        reader.fill(&mut resumed, 10.0);
        assert_eq!(resumed, [0.5; 32]);
        assert_eq!(shared.queued_frames(), Some(FRAMES));
        assert_eq!(shared.through(), 10.0 + 32.0 / reader.rate);
        assert_eq!(shared.ended.load(Ordering::Acquire), 0);
        assert_eq!(shared.underruns(), UnderrunCounts { mixer: 0, backend: 1 });
        assert_eq!(Clock::new(Some(10.0)).delivered_at(&shared, 10.0), Some(10.0));
        Ok(())
    }

    #[test]
    fn a_second_producer_stall_can_use_extra_audio_without_delaying_a_seek() {
        // Four periods at the observed 44.1 kHz callback size outlast a full 50 ms mix queue.
        const PERIOD: usize = 682;
        let mut output = reader_at(1, 44_100);
        let shared = output.shared.clone();
        let mut data = [0.0f32; PERIOD];
        let mut written = 0;
        for stall in 0..2 {
            while !shared.prefetched() {
                push(&shared, 1, written as f64 / output.rate, [0.5; 2]);
                written += FRAMES;
            }
            for step in 0..4 {
                output.fill(&mut data, f64::from(4 * stall + step) * PERIOD as f64 / output.rate);
            }
            assert_eq!(shared.mixer_padding_frames.load(Ordering::Relaxed), 424);
            assert_eq!(shared.underruns().mixer, 1);
        }
        assert_eq!(data, [0.5; PERIOD]);

        // Even with a larger refill target, one fresh period is enough to resume at a new position.
        shared.revision.store(2, Ordering::Release);
        for i in 0..PERIOD.div_ceil(FRAMES) {
            push(&shared, 2, 1.0 + (i * FRAMES) as f64 / output.rate, [-0.5; 2]);
        }
        output.fill(&mut data, 1.125);
        assert_eq!(data, [-0.5; PERIOD]);
        assert_eq!(shared.delay(), Some(0.125));
        assert_eq!(shared.underruns().mixer, 1);
    }

    #[test]
    fn extra_prefetch_requires_mixer_starvation_and_respects_larger_periods() {
        let mut output = reader_at(1, 48_000);
        let shared = output.shared.clone();
        let blocks = || shared.prefetch.load(Ordering::Relaxed);
        let mut data = [0.0f32; FRAMES];
        output.fill(&mut data, 0.0);
        push(&shared, 1, 0.0, [0.0; 2]);
        output.fill(&mut data, 0.125);
        shared.event(ErrorKind::Xrun, 0.15);
        assert_eq!(blocks(), 10);
        output.fill(&mut data, 0.25);
        assert_eq!(blocks(), 11);
        for i in 1..=20 {
            output.fill(&mut data, 0.25 + f64::from(i) * 0.125);
        }
        assert_eq!(blocks(), 19);
        output.fill(&mut [0.0f32; 4_096], 3.0);
        output.fill(&mut data, 3.125);
        assert_eq!(blocks(), 32);
    }

    #[test]
    fn prefetch_before_playback_is_bounded_and_tracks_the_largest_period() {
        let mut reader = reader(6);
        let queue = reader.shared.clone();
        assert_eq!(queue.prefetch.load(Ordering::Relaxed), 4);
        assert_eq!(queue.callback_frames.load(Ordering::Relaxed), 0);
        for (frames, blocks) in [(64, 4), (513, 6), (1024, 8), (128, 8)] {
            reader.fill(&mut vec![0.0f32; 6 * frames], 0.0);
            assert_eq!(queue.callback_frames.load(Ordering::Relaxed), frames);
            assert_eq!(queue.prefetch.load(Ordering::Relaxed), blocks);
        }
        queue.reserve_period(usize::MAX);
        assert_eq!(queue.prefetch.load(Ordering::Relaxed), queue.queue.capacity());
        assert_eq!(queue.callback_frames.load(Ordering::Relaxed), 128);
        reader.fill::<f32>(&mut [], 0.0);
        assert_eq!(queue.callback_frames.load(Ordering::Relaxed), 128);
    }

    #[test]
    fn seeking_replaces_the_current_partial_block_and_queued_audio() {
        let mut reader = reader(2);
        push(&reader.shared, 1, 0.0, [-0.5, 0.75]);
        push(&reader.shared, 1, 0.03125, [-0.5, 0.75]);
        let mut values = [0.0f32; 64];
        reader.fill(&mut values, 0.125);
        assert_eq!(values[..2], [-0.5, 0.75]);
        assert_eq!(reader.shared.delay(), Some(0.125));
        reader.fill(&mut values, 0.125 + 32.0 / 8192.0);
        assert_eq!(reader.shared.delay(), Some(0.125));
        reader.shared.revision.store(2, Ordering::Release);
        assert_eq!(reader.shared.delay(), None);
        push(&reader.shared, 2, 1.0, [0.25, 0.5]);
        reader.fill(&mut values, 1.0625);
        assert_eq!(reader.shared.delay(), Some(0.0625));
        assert!(values.as_chunks::<2>().0.iter().all(|pair| *pair == [0.25, 0.5]));
        reader.shared.revision.store(3, Ordering::Release);
        reader.fill(&mut values, 2.0);
        assert_eq!(values, [0.0; 64]);
        assert_eq!(reader.shared.underruns().total(), 0);
    }

    #[test]
    fn a_late_second_callback_cannot_rewind_the_first_period_or_erase_its_end() {
        let mut reader = reader(1);
        let shared = reader.shared.clone();
        push(&shared, 1, 1.0, [0.25, 0.25]);
        let clock = Clock::new(Some(1.0));
        // Each 128-frame period lasts exactly 15.625 ms. The second one is due 31.25 ms late.
        reader.fill(&mut [0.0f32; 128], 1.125);
        assert_eq!(clock.at(&shared, 1.1328125), 1.0078125);
        reader.fill(&mut [0.0f32; 128], 1.171875);
        assert_eq!(clock.at(&shared, 1.140625), 1.015625);
        assert_eq!(clock.at(&shared, 1.15625), 1.015625);
        assert_eq!(clock.at(&shared, 1.1796875), 1.0234375);
        assert_eq!(clock.at(&shared, 1.1875), 1.03125);
    }

    #[test]
    fn a_stalled_device_cannot_advance_past_the_last_delivered_sample() {
        let mut reader = reader(2);
        let shared = reader.shared.clone();
        push(&shared, 1, 2.0, [0.2, -0.3]);
        let clock = Clock::new(Some(2.0));
        assert_eq!(clock.at(&shared, 2.12), 2.0);
        reader.fill(&mut [0.0f32; 256], 2.125);
        assert_eq!(clock.at(&shared, 2.1328125), 2.0078125);
        assert_eq!(clock.at(&shared, 8.0), 2.015625);
        assert_eq!(Clock::default().at(&shared, 9.0), 9.0);
        shared.revision.store(2, Ordering::Release);
        assert_eq!(Clock::new(Some(8.0)).at(&shared, 8.5), 8.0);
    }

    #[test]
    fn route_changes_mute_the_old_stream_and_freeze_at_the_first_interruption() {
        for kind in [
            ErrorKind::DeviceChanged,
            ErrorKind::DeviceNotAvailable,
            ErrorKind::StreamInvalidated,
        ] {
            let mut reader = reader(2);
            let shared = reader.shared.clone();
            push(&shared, 1, 1.0, [0.5, 0.5]);
            push(&shared, 1, 1.03125, [0.5, 0.5]);
            reader.fill(&mut [0.0f32; 256], 1.125);
            shared.event(kind, 1.1328125);
            shared.event(ErrorKind::DeviceNotAvailable, 1.25);
            assert!(shared.check_progress(Some(1.0), 1.26).is_err());
            assert_eq!(Clock::new(Some(1.0)).at(&shared, 1.26), 1.0078125);
            let mut buffer = [0u16; FRAMES * 2];
            reader.fill(&mut buffer, 1.5);
            assert_eq!(buffer, [u16::EQUILIBRIUM; FRAMES * 2]);
            assert_eq!(reader.index, 128);
            assert_eq!(shared.queue.len(), 1);
            assert_eq!(shared.underruns().total(), 0);
        }
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn alsa_startup_errors_can_recover_before_the_first_callback_but_never_hide_a_stall() {
        let mut reader = reader(2);
        let shared = reader.shared.clone();
        let start = Some(1.0);
        for i in 0..400 {
            shared.event(ErrorKind::BackendError, 1.0 + f64::from(i) / 100000.0);
        }
        assert!(shared.check_progress(start, 1.01).is_ok());
        assert!(shared.startup_issue.load(Ordering::Relaxed));
        let clock = Clock::new(start);
        assert_eq!(clock.at(&shared, 1.01), 1.0);
        push(&shared, 1, 1.0, [0.25, 0.5]);
        let mut data = [0.0f32; 256];
        reader.fill(&mut data, 1.125);
        assert_eq!(data[..2], [0.25, 0.5]);
        assert_eq!(clock.at(&shared, 1.1328125), 1.0078125);
        assert_eq!(shared.underruns().total(), 0);
        shared.event(ErrorKind::BackendError, 1.1328125);
        assert!(shared.check_progress(start, 1.14).is_err());
        reader.fill(&mut data, 1.25);
        assert_eq!(data, [0.0; 256]);
        let silent = Shared::new(48000);
        silent.revision.store(1, Ordering::Relaxed);
        silent.event(ErrorKind::BackendError, 1.1);
        assert!(silent.check_progress(start, 1.0 + STALL_LIMIT + 0.1).is_err());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn alsa_can_prepare_after_an_xrun_until_the_next_nonempty_callback() {
        let mut reader = reader(2);
        let shared = reader.shared.clone();
        push(&shared, 1, 1.0, [0.25, 0.5]);
        let mut data = [0.0f32; 256];
        reader.fill(&mut data, 1.125);
        let clock = Clock::new(Some(1.0));
        assert_eq!(clock.at(&shared, 1.1328125), 1.0078125);
        shared.event(ErrorKind::Xrun, 1.140625);
        reader.fill(&mut [0.0f32; 0], 1.25);
        for i in 0..400 {
            shared.event(ErrorKind::BackendError, 1.25 + f64::from(i) / 100000.0);
        }
        assert!(shared.check_progress(Some(1.0), 1.5).is_ok());
        assert_eq!(clock.at(&shared, 1.5), 1.015625);
        assert_eq!(shared.underruns().total(), 1);
        assert!(!shared.startup_issue.load(Ordering::Relaxed));
        reader.fill(&mut data, 1.625);
        assert_eq!(data[..2], [0.25, 0.5]);
        assert_eq!(clock.at(&shared, 1.6328125), 1.0234375);

        // An unrelated error after successful delivery must still stop this stream.
        shared.event(ErrorKind::BackendError, 1.64);
        assert!(shared.check_progress(Some(1.0), 1.65).is_err());
    }

    #[test]
    #[cfg(target_os = "linux")]
    fn alsa_recovery_never_extends_a_stall_or_masks_a_device_change() {
        let mut reader = reader(2);
        let shared = reader.shared.clone();
        push(&shared, 1, 1.0, [0.5, 0.5]);
        reader.fill(&mut [0.0f32; 256], 1.125);
        for at in [1.25, 2.0, 3.0, 4.0] {
            shared.event(ErrorKind::Xrun, at);
            shared.event(ErrorKind::BackendError, at);
        }
        assert!(shared.check_progress(Some(1.0), 4.0).is_ok());
        assert!(shared.check_progress(Some(1.0), 1.25 + STALL_LIMIT).is_err());
        shared.event(ErrorKind::DeviceChanged, 4.275);
        let mut data = [1.0f32; 256];
        reader.fill(&mut data, 4.5);
        assert_eq!(data, [0.0; 256]);
        assert_eq!(shared.interrupted_at(), 4.275);
    }

    #[test]
    fn device_loss_or_a_reroute_before_the_first_callback_still_interrupts_immediately() {
        for kind in [
            ErrorKind::DeviceChanged,
            ErrorKind::DeviceNotAvailable,
            ErrorKind::HostUnavailable,
            ErrorKind::StreamInvalidated,
            ErrorKind::PermissionDenied,
        ] {
            let mut reader = reader(1);
            reader.shared.event(kind, 0.0);
            push(&reader.shared, 1, 0.0, [0.5, 0.5]);
            let mut data = [1.0f32; FRAMES];
            reader.fill(&mut data, 0.125);
            assert!(reader.shared.check_progress(Some(0.0), 0.125).is_err());
            assert_eq!(data, [0.0; FRAMES]);
            assert_eq!(reader.shared.delay(), None);
        }
    }

    #[test]
    fn recovery_counts_frames_even_if_the_first_xrun_precedes_the_first_sample() {
        let mut reader = reader(2);
        let shared = reader.shared.clone();
        shared.event(ErrorKind::Xrun, 80.0);
        push(&shared, 1, 80.0, [0.5, 0.5]);
        reader.fill(&mut [0.0f32; 256], 82.0);
        assert!(!shared.unstable());
        shared.event(ErrorKind::Xrun, 82.5);
        assert!(shared.unstable());
    }

    #[test]
    fn only_close_device_underruns_in_one_active_revision_trigger_a_retry() {
        let shared = Shared::new(48000);
        let deliver = |frames| shared.delivered_frames.store(frames, Ordering::Release);
        shared.event(ErrorKind::Xrun, 0.0);
        assert!(!shared.unstable());
        shared.revision.store(1, Ordering::Release);
        deliver(6000);
        shared.event(ErrorKind::Xrun, 0.125);
        assert!(!shared.unstable());
        deliver(18_001);
        shared.event(ErrorKind::Xrun, 2.125);
        assert!(!shared.unstable());
        deliver(30_001);
        shared.event(ErrorKind::Xrun, 4.125);
        assert!(shared.unstable());
        shared.revision.store(2, Ordering::Release);
        shared.event(ErrorKind::Xrun, 4.25);
        shared.event(ErrorKind::RealtimeDenied, 4.5);
        assert!(!shared.unstable());
        shared.event(ErrorKind::Xrun, 6.25);
        assert!(shared.unstable());
        shared.ended.store(2, Ordering::Release);
        assert!(!shared.unstable());
        shared.revision.store(3, Ordering::Release);
        shared.event(ErrorKind::Xrun, 6.4);
        shared.event(ErrorKind::Xrun, 6.5);
        shared.event(ErrorKind::DeviceNotAvailable, 6.6);
        assert!(!shared.unstable());
    }

    #[test]
    fn harmless_device_warnings_do_not_end_the_stream() {
        let mut reader = reader(1);
        let shared = reader.shared.clone();
        shared.event(ErrorKind::RealtimeDenied, 0.0);
        shared.event(ErrorKind::Xrun, 0.125);
        assert!(shared.priority_limited.load(Ordering::Relaxed));
        assert_eq!(shared.underruns().total(), 1);
        push(&shared, 1, 0.0, [0.5, 0.5]);
        let mut buffer = [0.0f32; FRAMES];
        reader.fill(&mut buffer, 0.25);
        assert_eq!(buffer, [0.5; FRAMES]);
        assert!(shared.check_progress(Some(0.0), 0.3).is_ok());
    }

    #[test]
    fn stuck_output_is_detected_during_startup_and_until_the_last_block_is_drained() {
        let mut reader = reader(1);
        let shared = reader.shared.clone();
        let start = Some(1.0);
        let deadline = 1.0 + STALL_LIMIT;
        assert!(shared.check_progress(None, deadline + 1.0).is_ok());
        assert!(shared.check_progress(start, deadline).is_ok());
        assert!(shared.check_progress(start, deadline + 0.001).is_err());
        push(&shared, 1, 1.0, [0.5, 0.5]);
        let mut block = shared.queue.pop().expect("queued block");
        block.tail = Some(Tail {
            frames: FRAMES,
            through: 1.0 + FRAMES as f64 / reader.rate,
        });
        assert!(shared.queue.push(block).is_ok());
        reader.fill(&mut [0.0f32; FRAMES / 2], 1.125);
        let due = deadline + 0.125 + 0.015625;
        assert!(shared.check_progress(start, due).is_ok());
        assert!(shared.check_progress(start, due + 0.001).is_err());
        reader.fill(&mut [0.0f32; FRAMES / 2], 1.140625);
        assert!(shared.check_progress(start, 60.0).is_ok());
        assert_eq!(Clock::new(start).at(&shared, 60.0), 1.03125);
        assert_eq!(shared.underruns().total(), 0);
        shared.revision.store(2, Ordering::Release);
        assert!(shared.check_progress(Some(60.0), 64.0).is_err());
    }

    #[test]
    fn adapt_output_channels_and_pad_an_underrun_with_digital_silence() {
        let mut mono = reader(1);
        push(&mono.shared, 1, 0.0, [-0.25, 0.75]);
        mono.fill(&mut [0i16; 1], 0.0);
        let mut samples = [0i16; FRAMES + 3];
        mono.fill(&mut samples, 0.01);
        assert_eq!(samples[0], 8192);
        assert_eq!(samples[FRAMES - 1..], [0; 4]);
        assert_eq!(mono.shared.underruns().total(), 1);
        mono.shared.ended.store(1, Ordering::Release);
        mono.fill(&mut samples, 0.1);
        assert_eq!(mono.shared.underruns().total(), 1);
        let mut surround = reader(6);
        push(&surround.shared, 1, 0.0, [0.5, -0.5]);
        let mut samples = [0u16; 6];
        surround.fill(&mut samples, 0.0);
        assert_eq!(samples, [49152, 16384, 32768, 32768, 32768, 32768]);
    }

    #[test]
    fn routing_uses_numbered_pairs_and_averages_only_unpaired_or_mono_outputs() {
        for mono in [false, true] {
            for channels in 1..=10 {
                let mut reader = reader(channels);
                let profile = ChannelMix {
                    mono,
                    pairs: [100, 0, 50, 25],
                };
                reader.routing = profile.into();
                push(&reader.shared, 1, 0.0, [-0.25, 0.75]);
                let mut samples = vec![f32::NAN; channels * (FRAMES + 1)];
                // Start in a callback that fits the queue. The next callback runs one frame short.
                reader.fill(&mut samples[..channels], 0.0);
                reader.fill(&mut samples[channels..], 1.0 / 8192.0);
                assert_eq!(reader.shared.underruns().total(), 1);
                for (i, &actual) in samples[..channels].iter().enumerate() {
                    let gain = f32::from(*profile.pairs.get(i / 2).unwrap_or(&0)) / 100.0;
                    let expected = if mono || (i % 2 == 0 && i + 1 == channels) {
                        0.25
                    } else {
                        [-0.25, 0.75][i % 2]
                    };
                    assert_eq!(actual, expected * gain, "mono={mono} channels={channels} index={i}");
                }
                assert_eq!(samples[channels * FRAMES..], vec![0.0; channels]);
            }
        }
    }

    #[test]
    fn mono_cancels_opposite_phases_and_disabled_unsigned_pairs_use_the_midpoint() {
        let mut reader = reader(6);
        reader.routing = ChannelMix {
            mono: true,
            pairs: [0, 100, 50, 0],
        }
        .into();
        push(&reader.shared, 1, 0.0, [0.5, -0.5]);
        push(&reader.shared, 1, 0.1, [0.75, 0.25]);
        let mut samples = [0u16; 6 * (FRAMES + 1)];
        reader.fill(&mut samples, 0.0);
        assert!(samples[..6 * FRAMES].iter().all(|&s| s == 32768));
        assert_eq!(samples[6 * FRAMES..], [32768, 32768, 49152, 49152, 40960, 40960]);
    }

    #[test]
    fn a_mix_change_preserves_audio_already_queued_for_the_same_revision() -> Result<()> {
        let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,2,E\n", None, None)?;
        player.play(0.0);
        let reader = reader(2);
        let shared = reader.shared.clone();
        let (tx, rx) = channel();
        tx.send(Change::Mix {
            revision: 1,
            plan: Plan::new(&player, Controls::default()),
            restart: Some(0.0),
        })?;
        let mixer = Mixer::new(None, 8192)?;
        let worker = thread::spawn(move || produce(mixer, rx, shared));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !reader.shared.prefetched() && Instant::now() < deadline && !worker.is_finished() {
            thread::yield_now();
        }
        player.set_auto(false);
        tx.send(Change::Mix {
            revision: 1,
            plan: Plan::new(&player, Controls::default()),
            restart: None,
        })?;
        drop(tx);
        worker.join().expect("mixer joined")?;
        assert!(reader.shared.prefetched());
        let first = reader.shared.queue.pop().context("queued audio")?;
        assert_eq!((first.revision, first.first_time), (1, 0.0));
        let latest = reader.shared.faders.read().context("muted mix")?;
        assert!(first.levels.serial < latest.serial);
        assert_eq!(latest.controls.hits, 0.0);
        assert!(first.samples.iter().any(|s| s.mix(Controls::default())[0] != 0.0));
        Ok(())
    }

    #[test]
    fn a_pending_seek_supersedes_an_invalid_plan_and_shutdown_works_with_a_full_queue() -> Result<()> {
        let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,2,E\n", None, None)?;
        player.play(0.0);
        let reader = reader(2);
        let shared = reader.shared.clone();
        let (tx, rx) = channel();
        let controls = Controls {
            guide: f32::NAN,
            ..Default::default()
        };
        tx.send(Change::Mix {
            revision: 1,
            plan: Plan::new(&player, controls),
            restart: Some(0.0),
        })?;
        shared.revision.store(2, Ordering::Release);
        tx.send(Change::Mix {
            revision: 2,
            plan: Plan::new(&player, Controls::default()),
            restart: Some(0.5),
        })?;
        let mixer = Mixer::new(None, 8192)?;
        let worker = thread::spawn(move || produce(mixer, rx, shared));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !reader.shared.prefetched() && Instant::now() < deadline && !worker.is_finished() {
            thread::yield_now();
        }
        drop(tx);
        worker.join().expect("mixer joined")?;
        assert!(reader.shared.prefetched());
        let first = reader.shared.queue.pop().context("expected queued audio")?;
        assert_eq!((first.revision, first.first_time), (2, 0.5));
        assert!(first.samples.iter().any(|s| s.mix(Controls::default())[0] != 0.0));
        Ok(())
    }
}
