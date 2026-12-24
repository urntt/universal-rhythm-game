//! A bounded queue between the decoding thread and the output device.
//!
//! A revision invalidates both queued blocks and a partially consumed block. All decoder state, allocations,
//! transport changes and time stretching stay on the producer side. The callback only drains ready frames.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow, bail, ensure};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{ErrorKind, FromSample, SampleFormat, SizedSample, StreamConfig};
use crossbeam_queue::ArrayQueue;
use urg_audio::stretch::Stereo;

use super::{Mixer, Plan, Track};

const FRAMES: usize = 256;
const PREFETCH: f64 = 0.050;
const REFILL: Duration = Duration::from_millis(1);

struct Block {
    revision: u64,
    first_time: f64,
    samples: [Stereo; FRAMES],
}

struct Shared {
    queue: ArrayQueue<Block>,
    revision: AtomicU64,
    observed: AtomicU64,
    ended: AtomicU64,
    delay: AtomicU64,
    underruns: AtomicU64,
}

impl Shared {
    fn new(rate: u32) -> Self {
        let blocks = (PREFETCH * f64::from(rate) / FRAMES as f64).ceil() as usize;
        Self {
            queue: ArrayQueue::new(blocks.max(4)),
            revision: AtomicU64::new(0),
            observed: AtomicU64::new(0),
            ended: AtomicU64::new(0),
            delay: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
        }
    }

    fn current(&self) -> u64 {
        self.revision.load(Ordering::Acquire)
    }

    fn delay(&self) -> Option<f64> {
        let current = self.current();
        (current != 0 && self.observed.load(Ordering::Acquire) == current)
            .then(|| f64::from_bits(self.delay.load(Ordering::Relaxed)))
    }
}

struct Reader {
    shared: Arc<Shared>,
    block: Option<Block>,
    index: usize,
    rate: f64,
    channels: usize,
}

impl Reader {
    fn next(&mut self) -> bool {
        // Re-read after each pop. A new seek may have published its first block during this callback.
        while self.index == FRAMES || self.block.as_ref().is_none_or(|b| b.revision != self.shared.current()) {
            self.block = self.shared.queue.pop();
            self.index = 0;
            if self.block.is_none() {
                return false;
            }
        }
        true
    }

    fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], playback: f64) {
        data.fill(T::EQUILIBRIUM);
        let mut written = 0;
        let mut measured = None;
        let total = data.len() / self.channels;
        while written < total {
            if !self.next() {
                if self.shared.ended.load(Ordering::Acquire) != self.shared.current() && self.shared.delay().is_some() {
                    self.shared.underruns.fetch_add(1, Ordering::Relaxed);
                }
                break;
            }
            let Some(block) = self.block.as_ref() else { break };
            let revision = block.revision;
            if measured != Some(revision) {
                // The callback timestamp refers to the first frame of this device buffer. An application
                // block can begin anywhere in it, or the first device frame can be partway into a block.
                let wall = playback + written as f64 / self.rate;
                let cursor = block.first_time + self.index as f64 / self.rate;
                self.shared
                    .delay
                    .store((wall - cursor).max(0.0).to_bits(), Ordering::Relaxed);
                self.shared.observed.store(revision, Ordering::Release);
                measured = Some(revision);
            }
            let count = (FRAMES - self.index).min(total - written);
            let destination = &mut data[written * self.channels..(written + count) * self.channels];
            let frames = &block.samples[self.index..self.index + count];
            for (frame, &[left, right]) in destination.chunks_exact_mut(self.channels).zip(frames) {
                if self.channels == 1 {
                    frame[0] = T::from_sample((left + right) * 0.5);
                } else {
                    frame[0] = T::from_sample(left);
                    frame[1] = T::from_sample(right);
                }
            }
            written += count;
            self.index += count;
        }
    }
}

struct Change {
    revision: u64,
    plan: Plan,
    // None keeps both the transport anchor and the audio already queued for this revision.
    restart: Option<f64>,
}

fn produce(mut mixer: Mixer, changes: Receiver<Change>, shared: Arc<Shared>) -> Result<()> {
    let mut revision = 0;
    loop {
        let change = if mixer.next_time().is_none() {
            let Ok(change) = changes.recv() else { return Ok(()) };
            Some(change)
        } else if shared.queue.is_full() {
            match changes.recv_timeout(REFILL) {
                Ok(change) => Some(change),
                Err(RecvTimeoutError::Timeout) => continue,
                Err(RecvTimeoutError::Disconnected) => return Ok(()),
            }
        } else {
            match changes.try_recv() {
                Ok(change) => Some(change),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => return Ok(()),
            }
        };
        if let Some(change) = change {
            if shared.current() != change.revision {
                continue;
            }
            if let Some(now) = change.restart {
                revision = change.revision;
                while shared.queue.pop().is_some() {}
                mixer.apply(change.plan, now)?;
            } else {
                mixer.update_mix(change.plan)?;
                // The queue might still be full, or playback may have just ended.
                continue;
            }
        }
        if let Some(first_time) = mixer.next_time() {
            let mut block = Block {
                revision,
                first_time,
                samples: [[0.0; 2]; FRAMES],
            };
            mixer.render(&mut block.samples)?;
            if shared.current() == revision {
                // Only this thread pushes and it checked for a free slot before rendering.
                ensure!(
                    shared.queue.push(block).is_ok(),
                    "audio producer exceeded the queue capacity"
                );
            }
        }
        if mixer.next_time().is_none() {
            shared.ended.store(revision, Ordering::Release);
        }
    }
}

/// The default output device for one song. Use the same monotonic origin as the player's transport.
pub struct Output {
    _stream: cpal::Stream,
    worker: Option<JoinHandle<()>>,
    sender: Option<Sender<Change>>,
    errors: Receiver<anyhow::Error>,
    shared: Arc<Shared>,
    start: Option<f64>,
    rate: u32,
}

impl Output {
    /// Start the system output in silence. Playback begins only after [`Self::apply`].
    ///
    /// # Errors
    ///
    /// Reports unavailable devices, a format the mixer cannot support, or failure to start the worker.
    pub fn open(origin: Instant, track: Option<Track>) -> Result<Self> {
        let host = cpal::default_host();
        let device = host.default_output_device().context("no default output device")?;
        let supported = device.default_output_config()?;
        let config = supported.config();
        let rate = config.sample_rate;
        let mixer = Mixer::new(track, rate)?;
        ensure!(config.channels != 0, "invalid output channel count");
        let shared = Arc::new(Shared::new(rate));
        let (fail, errors) = channel();
        let reader = Reader {
            shared: shared.clone(),
            block: None,
            index: 0,
            rate: f64::from(rate),
            channels: usize::from(config.channels),
        };
        macro_rules! stream {
            ($sample:ty) => {
                stream::<$sample>(&device, config, reader, origin, fail.clone())?
            };
        }
        let stream = match supported.sample_format() {
            SampleFormat::I8 => stream!(i8),
            SampleFormat::I16 => stream!(i16),
            SampleFormat::I24 => stream!(cpal::I24),
            SampleFormat::I32 => stream!(i32),
            SampleFormat::I64 => stream!(i64),
            SampleFormat::U8 => stream!(u8),
            SampleFormat::U16 => stream!(u16),
            SampleFormat::U32 => stream!(u32),
            SampleFormat::U64 => stream!(u64),
            SampleFormat::F32 => stream!(f32),
            SampleFormat::F64 => stream!(f64),
            other => bail!("unsupported device sample format {other}"),
        };
        stream.play()?;
        let (sender, changes) = channel();
        let queue = shared.clone();
        let worker = thread::Builder::new().name("urg-mixer".into()).spawn(move || {
            if let Err(error) = produce(mixer, changes, queue) {
                let _ = fail.send(error);
            }
        })?;
        Ok(Self {
            _stream: stream,
            sender: Some(sender),
            worker: Some(worker),
            errors,
            shared,
            start: None,
            rate,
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
        self.start = plan.active(now).then_some(now);
        self.send(revision, plan, Some(now))
    }

    /// Change the mix after buffered samples, without discarding audio or resetting the output clock.
    /// Playback timing, rate, loops and seeks are only changed by [`Self::apply`].
    ///
    /// # Errors
    ///
    /// Reports device failures and a disconnected mixer.
    pub fn update_mix(&self, plan: Plan) -> Result<()> {
        self.check()?;
        self.send(self.shared.current(), plan, None)
    }

    fn send(&self, revision: u64, plan: Plan, restart: Option<f64>) -> Result<()> {
        self.sender
            .as_ref()
            .context("audio output closed")?
            .send(Change {
                revision,
                plan,
                restart,
            })
            .map_err(|_| anyhow!("audio mixer stopped"))
    }

    /// Check for errors reported asynchronously by the device or decoder.
    ///
    /// # Errors
    ///
    /// Returns the next reported error. Replace this output or continue in silent preview mode.
    pub fn check(&self) -> Result<()> {
        if let Ok(error) = self.errors.try_recv() {
            return Err(error);
        }
        ensure!(
            self.worker.as_ref().is_some_and(|worker| !worker.is_finished()),
            "audio mixer stopped"
        );
        Ok(())
    }

    /// Estimate the monotonic time of the audible sample. Hold the start during initial buffering.
    pub fn audible_time(&self, now: f64) -> f64 {
        self.start
            .map_or(now, |start| self.delay().map_or(start, |lag| (now - lag).max(start)))
    }

    /// Estimated seconds from the start of mixing to delivery, based on callback timestamps.
    pub fn delay(&self) -> Option<f64> {
        self.shared.delay()
    }

    /// Number of callbacks that ran out of prepared samples after playback started.
    pub fn underruns(&self) -> u64 {
        self.shared.underruns.load(Ordering::Relaxed)
    }

    /// Actual sample rate requested from the system device.
    pub fn rate(&self) -> u32 {
        self.rate
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.shared.revision.fetch_add(1, Ordering::AcqRel);
        drop(self.sender.take());
        if self.worker.take().is_some_and(|worker| worker.join().is_err()) {
            eprintln!("The audio worker terminated unexpectedly.");
        }
    }
}

fn stream<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mut reader: Reader,
    origin: Instant,
    errors: Sender<anyhow::Error>,
) -> Result<cpal::Stream> {
    let diagnostics = reader.shared.clone();
    Ok(device.build_output_stream(
        config,
        move |data: &mut [T], info| {
            let timestamp = info.timestamp();
            let lead = timestamp.playback.duration_since(timestamp.callback);
            reader.fill(data, origin.elapsed().as_secs_f64() + lead.as_secs_f64());
        },
        move |error| match error.kind() {
            ErrorKind::DeviceChanged => {}
            ErrorKind::Xrun => {
                diagnostics.underruns.fetch_add(1, Ordering::Relaxed);
            }
            _ => {
                let _ = errors.send(error.into());
            }
        },
        None,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Player;
    use crate::audio::Controls;

    fn reader(channels: usize) -> Reader {
        let shared = Arc::new(Shared::new(8192));
        shared.revision.store(1, Ordering::Release);
        Reader {
            shared,
            block: None,
            index: 0,
            rate: 8192.0,
            channels,
        }
    }

    fn push(shared: &Shared, revision: u64, first_time: f64, frame: Stereo) {
        assert!(
            shared
                .queue
                .push(Block {
                    revision,
                    first_time,
                    samples: [frame; FRAMES]
                })
                .is_ok()
        );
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
        assert_eq!(reader.shared.underruns.load(Ordering::Relaxed), 0);
    }

    #[test]
    fn adapt_output_channels_and_pad_an_underrun_with_digital_silence() {
        let mut mono = reader(1);
        push(&mono.shared, 1, 0.0, [-0.25, 0.75]);
        let mut samples = [0i16; FRAMES + 4];
        mono.fill(&mut samples, 0.01);
        assert_eq!(samples[0], 8192);
        assert_eq!(samples[FRAMES..], [0; 4]);
        assert_eq!(mono.shared.underruns.load(Ordering::Relaxed), 1);
        mono.shared.ended.store(1, Ordering::Release);
        mono.fill(&mut samples, 0.1);
        assert_eq!(mono.shared.underruns.load(Ordering::Relaxed), 1);
        let mut surround = reader(6);
        push(&surround.shared, 1, 0.0, [0.5, -0.5]);
        let mut samples = [0u16; 6];
        surround.fill(&mut samples, 0.0);
        assert_eq!(samples, [49152, 16384, 32768, 32768, 32768, 32768]);
    }

    #[test]
    fn a_mix_change_preserves_audio_already_queued_for_the_same_revision() -> Result<()> {
        let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,2,E\n", None, None)?;
        player.play(0.0);
        let reader = reader(2);
        let shared = reader.shared.clone();
        let (tx, rx) = channel();
        tx.send(Change {
            revision: 1,
            plan: Plan::new(&player, Controls::default()),
            restart: Some(0.0),
        })?;
        let mixer = Mixer::new(None, 8192)?;
        let worker = thread::spawn(move || produce(mixer, rx, shared));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !reader.shared.queue.is_full() && Instant::now() < deadline && !worker.is_finished() {
            thread::yield_now();
        }
        player.set_auto(false);
        tx.send(Change {
            revision: 1,
            plan: Plan::new(&player, Controls::default()),
            restart: None,
        })?;
        drop(tx);
        worker.join().expect("mixer joined")?;
        assert!(reader.shared.queue.is_full());
        let first = reader.shared.queue.pop().context("queued audio")?;
        assert_eq!((first.revision, first.first_time), (1, 0.0));
        assert!(first.samples.iter().any(|s| s[0] != 0.0));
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
        tx.send(Change {
            revision: 1,
            plan: Plan::new(&player, controls),
            restart: Some(0.0),
        })?;
        shared.revision.store(2, Ordering::Release);
        tx.send(Change {
            revision: 2,
            plan: Plan::new(&player, Controls::default()),
            restart: Some(0.5),
        })?;
        let mixer = Mixer::new(None, 8192)?;
        let worker = thread::spawn(move || produce(mixer, rx, shared));
        let deadline = Instant::now() + Duration::from_secs(5);
        while !reader.shared.queue.is_full() && Instant::now() < deadline && !worker.is_finished() {
            thread::yield_now();
        }
        drop(tx);
        worker.join().expect("mixer joined")?;
        assert!(reader.shared.queue.is_full());
        let first = reader.shared.queue.pop().context("expected queued audio")?;
        assert_eq!((first.revision, first.first_time), (2, 0.5));
        assert!(first.samples.iter().any(|s| s[0] != 0.0));
        Ok(())
    }
}
