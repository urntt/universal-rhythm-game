//! Feed an overlapping PCM window to the preview mixer, retaining the compressed file for random access.

mod cache;
mod recording;
#[cfg(test)]
mod tests;

use std::io::{Cursor, ErrorKind};
use std::num::NonZeroU32;
use std::ops::Range;
use std::sync::Arc;

use anyhow::{Context, Result, ensure};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{CODEC_TYPE_AAC, CodecParameters, Decoder};
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::units::{Time, TimeBase};
use urg_audio::analysis::{BUCKET_SAMPLES, Peak, Waveform, WaveformBuilder};
use urg_audio::loading::{Limits, Sound, Strategy, Use, choose};
use urg_audio::stretch::Stereo;

use self::cache::Cache;
use self::recording::Samples;
pub use self::recording::{LoadStatus, Loading, Recording};
use super::MAX_SAMPLE_RATE;

// A grain at 4x can still read more than a tenth of a second behind the nominal sample position.
const OVERLAP: f64 = 0.2;
// Limit the extra decoding work in one pass. The mixer must finish the next
// block before the device consumes the audio already in its queue.
const REFILL: f64 = 0.050;
const PREROLL: f64 = 0.25;
const MAX_CHANNELS: usize = 32;
const MAX_PACKET_SAMPLES: usize = 4 * 1024 * 1024;

struct Stream {
    source: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    id: u32,
    base: TimeBase,
    start: u64,
    rate: NonZeroU32,
    length: Option<usize>,
    media: Range<usize>,
    skip_intro: bool,
    packet: Vec<Stereo>,
    #[cfg(test)]
    work: tests::Work,
}

/// The samples of an AAC track that its MP4 edit list presents, when Symphonia neither applies the edit itself nor
/// compensates for the encoder's delay and padding in another way, so that the edit is never applied twice.
fn mp4_edit(bytes: &[u8], track: u32, params: &CodecParameters, rate: NonZeroU32) -> Option<Range<usize>> {
    let base = params.time_base?;
    if params.codec != CODEC_TYPE_AAC
        || params.start_ts != 0
        || params.delay.unwrap_or(0) != 0
        || params.padding.unwrap_or(0) != 0
        || base.numer != 1
        || base.denom != rate.get()
    {
        return None;
    }
    urg_video::mp4::audio_edit(bytes, track, rate, params.n_frames?)
}

impl Stream {
    fn open(bytes: Arc<[u8]>) -> Result<Self> {
        let media = MediaSourceStream::new(Box::new(Cursor::new(bytes.clone())), Default::default());
        let options = FormatOptions {
            enable_gapless: true,
            ..Default::default()
        };
        let source = symphonia::default::get_probe()
            .format(&Default::default(), media, &options, &Default::default())?
            .format;
        let track = source.default_track().context("missing audio track")?;
        let params = &track.codec_params;
        let rate = params
            .sample_rate
            .and_then(NonZeroU32::new)
            .filter(|n| n.get() <= MAX_SAMPLE_RATE)
            .context("invalid sample rate")?;
        let base = params.time_base.unwrap_or_else(|| TimeBase::new(1, rate.get()));
        ensure!(base.numer != 0 && base.denom != 0, "invalid audio time base");
        let edit = mp4_edit(&bytes, track.id, params, rate);
        let length = edit.as_ref().map(|range| range.len()).or_else(|| {
            params
                .n_frames
                .map(|n| frames(base.calc_time(n), rate))
                .filter(|n| *n > 0)
        });
        let decoder = symphonia::default::get_codecs().make(params, &Default::default())?;
        let media = edit.unwrap_or(0..usize::MAX);
        Ok(Self {
            id: track.id,
            start: params.start_ts,
            source,
            decoder,
            base,
            rate,
            length,
            skip_intro: media.start as f64 > PREROLL * f64::from(rate.get()),
            media,
            packet: Vec::new(),
            #[cfg(test)]
            work: tests::Work::default(),
        })
    }

    fn seek(&mut self, first: usize) -> Result<()> {
        // Vorbis needs its previous transform block and MP3 may need the earlier bit reservoir.
        let media_frame = first.saturating_add(self.media.start);
        let time = (media_frame as f64 / f64::from(self.rate.get()) - PREROLL).max(0.0);
        let ts = self.base.calc_timestamp(Time::from(time)).saturating_add(self.start);
        self.source
            .seek(SeekMode::Accurate, SeekTo::TimeStamp { ts, track_id: self.id })?;
        self.skip_intro = false;
        if self.decoder.codec_params().codec == CODEC_TYPE_AAC {
            // Symphonia 0.5 resets the overlap buffers but keeps the AAC noise
            // generator's state. A seek must not inherit noise from an unrelated section.
            self.decoder = symphonia::default::get_codecs().make(self.decoder.codec_params(), &Default::default())?;
        } else {
            self.decoder.reset();
        }
        #[cfg(test)]
        {
            self.work.seeks += 1;
        }
        Ok(())
    }

    fn next(&mut self) -> Result<Option<usize>> {
        // A long edit can discard many packets. Wait until the first read so
        // starting playback in the middle only needs a single seek.
        if self.skip_intro {
            self.seek(0)?;
        }
        loop {
            let packet = match self.source.next_packet() {
                Ok(packet) => packet,
                Err(Error::IoError(error)) if error.kind() == ErrorKind::UnexpectedEof => return Ok(None),
                Err(error) => return Err(error.into()),
            };
            if packet.track_id() != self.id {
                continue;
            }
            let start = frames(self.base.calc_time(packet.ts().saturating_sub(self.start)), self.rate);
            if start >= self.media.end {
                return Ok(None);
            }
            let audio = self.decoder.decode(&packet)?;
            let spec = *audio.spec();
            ensure!(
                spec.rate == self.rate.get(),
                "audio sample rate changed during playback"
            );
            let channels = spec.channels.count();
            ensure!((1..=MAX_CHANNELS).contains(&channels), "invalid audio channel count");
            ensure!(
                audio.capacity() <= MAX_PACKET_SAMPLES / channels,
                "oversized audio packet"
            );
            // Priming samples must reach the decoder to populate its overlap state.
            // Trim afterwards, including cuts inside the first or last packet.
            let left = self.media.start.saturating_sub(start);
            let right = (self.media.end - start).min(audio.frames());
            if left >= right {
                continue;
            }
            let mut buffer = SampleBuffer::<f32>::new(audio.capacity() as u64, spec);
            buffer.copy_interleaved_ref(audio);
            self.packet.clear();
            self.packet.extend(
                buffer.samples()[left * channels..right * channels]
                    .chunks_exact(channels)
                    .map(stereo),
            );
            #[cfg(test)]
            {
                self.work.frames += self.packet.len();
            }
            return Ok(Some(start.saturating_sub(self.media.start)));
        }
    }
}

fn frames(time: Time, rate: NonZeroU32) -> usize {
    ((time.seconds as f64 + time.frac) * f64::from(rate.get())).round() as usize
}

fn stereo(frame: &[f32]) -> Stereo {
    let sample = |v: f32| if v.is_finite() { v.clamp(-1.0, 1.0) } else { 0.0 };
    let left = sample(frame[0]);
    let right = frame.get(1).map_or(left, |&v| sample(v));
    if frame.len() <= 2 {
        return [left, right];
    }
    // Fold the remaining channels into both sides at half gain, preserving front left/right balance.
    let rest = frame[2..].iter().map(|&v| sample(v)).sum::<f32>() / (frame.len() - 2) as f32;
    [(left + rest * 0.5) / 1.5, (right + rest * 0.5) / 1.5]
}

/// A continuous slice of a recording, in absolute source frames.
pub struct Window<'a> {
    /// Index of the first source frame.
    pub first: usize,
    /// Interleaved stereo frames beginning at `first`.
    pub frames: &'a [Stereo],
}

fn automatic(rate: NonZeroU32, length: Option<usize>) -> Strategy {
    let sound = Sound {
        seconds: length.map_or(f64::INFINITY, |n| n as f64 / f64::from(rate.get())),
        sample_rate: rate.get(),
        channels: 2,
    };
    choose(Use::Preview, &sound, &Limits::default())
}

fn scan(
    bytes: Arc<[u8]>,
    cancelled: impl Fn() -> bool,
    mut retain: impl FnMut(usize, &[Stereo]),
) -> Result<Option<Waveform>> {
    let mut stream = Stream::open(bytes)?;
    let mut builder = WaveformBuilder::new(2, stream.rate.get());
    let mut next = 0;
    let silence = [0.0; 2 * BUCKET_SAMPLES];
    let max = (Limits::default().decode_bytes as usize / size_of::<Peak>()) * BUCKET_SAMPLES;
    while let Some(start) = stream.next()? {
        if cancelled() {
            return Ok(None);
        }
        let mut gap = start.saturating_sub(next);
        ensure!(gap <= stream.rate.get() as usize, "discontinuity in audio timestamps");
        while gap > 0 {
            let count = gap.min(BUCKET_SAMPLES);
            builder.push(&silence[..count * 2]);
            gap -= count;
        }
        let discard = next.saturating_sub(start).min(stream.packet.len());
        retain(next.max(start), &stream.packet[discard..]);
        builder.push(stream.packet[discard..].as_flattened());
        next = next.max(start).saturating_add(stream.packet.len() - discard);
        ensure!(next <= max, "waveform exceeds analysis budget");
    }
    ensure!(next > 0, "empty recording");
    Ok(Some(builder.finish()))
}

/// Decode the start of a short sound whole, as stereo frames at its own rate, up to `max_seconds` (D816). A gap
/// in its timestamps is silence and an overlap keeps the earlier samples.
///
/// # Errors
///
/// Reports an unsupported or damaged file, a gap longer than a second, or a sound with no samples.
pub(super) fn decode_short(bytes: Arc<[u8]>, max_seconds: f64) -> Result<(NonZeroU32, Vec<Stereo>)> {
    let mut stream = Stream::open(bytes)?;
    let rate = stream.rate;
    let limit = (max_seconds.max(0.0) * f64::from(rate.get())) as usize;
    let mut pcm: Vec<Stereo> = Vec::new();
    while pcm.len() < limit
        && let Some(start) = stream.next()?
    {
        let gap = start.saturating_sub(pcm.len());
        ensure!(gap <= rate.get() as usize, "discontinuity in audio timestamps");
        pcm.resize((pcm.len() + gap).min(limit), [0.0; 2]);
        let discard = pcm.len().saturating_sub(start).min(stream.packet.len());
        let room = limit - pcm.len();
        let packet = &stream.packet[discard..];
        pcm.extend_from_slice(&packet[..packet.len().min(room)]);
    }
    ensure!(!pcm.is_empty(), "empty recording");
    Ok((rate, pcm))
}

/// A local audio track with a sliding playback window or a fully decoded recording.
pub struct Track {
    rate: NonZeroU32,
    source: Source,
}

enum Source {
    Live(Box<Reader>),
    Complete(Samples),
}

struct Reader {
    recording: Option<Arc<Recording>>,
    stream: Stream,
    pcm: Vec<Stereo>,
    first: usize,
    strategy: Strategy,
    loop_frames: usize,
    last_low: usize,
    cache: Option<Cache>,
    // Cache hits advance the window independently of the packet reader.
    cursor: usize,
    decoded_end: Option<usize>,
}

impl Track {
    /// Probe in-memory media and prepare the beginning of the recording.
    /// Automatic loading keeps short loops in the sliding window as their packets are read.
    ///
    /// # Errors
    ///
    /// Reports an unsupported recording, a damaged header or a decoding failure.
    pub fn open(bytes: Arc<[u8]>) -> Result<Self> {
        let stream = Stream::open(bytes)?;
        let strategy = automatic(stream.rate, stream.length);
        let mut reader = Reader::new(stream, strategy, None);
        reader.set_loop_limit(Loading::default());
        Self::prepare(reader)
    }

    /// Keep recently visited stereo samples in two-second chunks, in addition to the playback window.
    /// A budget smaller than one chunk selects streaming. Check [`Self::strategy`] for the actual choice.
    ///
    /// # Errors
    ///
    /// Reports the same failures as [`Self::open`].
    pub fn cached(bytes: Arc<[u8]>, cache_bytes: usize) -> Result<Self> {
        Self::prepare(Reader::streaming(Stream::open(bytes)?, Some(cache_bytes)))
    }

    fn prepare(mut reader: Reader) -> Result<Self> {
        reader.fill(0, 0..usize::MAX)?;
        ensure!(!reader.pcm.is_empty(), "empty recording");
        if reader.strategy == Strategy::Decode {
            return Ok(Self::complete(reader.stream.rate, Arc::new(reader.pcm)));
        }
        Ok(Self::live(reader))
    }

    fn live(reader: Reader) -> Self {
        Self {
            rate: reader.stream.rate,
            source: Source::Live(Box::new(reader)),
        }
    }

    fn complete(rate: NonZeroU32, samples: Samples) -> Self {
        Self {
            rate,
            source: Source::Complete(samples),
        }
    }

    /// Scan the compressed file on a separate worker, retaining only waveform summaries.
    /// The callback can stop a scan when the user opens another song. A cancelled scan returns `None`.
    ///
    /// # Errors
    ///
    /// Reports decoding errors, discontinuous timestamps or an oversized waveform.
    pub fn waveform(bytes: Arc<[u8]>, cancelled: impl Fn() -> bool) -> Result<Option<Waveform>> {
        scan(bytes, cancelled, |_, _| {})
    }

    /// Source frames per second.
    pub fn rate(&self) -> NonZeroU32 {
        self.rate
    }

    /// Duration from the header, or the decoded endpoint if reached.
    pub fn duration(&self) -> Option<f64> {
        self.length().map(|n| n as f64 / f64::from(self.rate().get()))
    }

    fn length(&self) -> Option<usize> {
        match &self.source {
            Source::Live(reader) => reader.stream.length,
            Source::Complete(samples) => Some(samples.len()),
        }
    }

    /// The current loading strategy, accounting for the header, budget and allocation failures.
    pub fn strategy(&self) -> Strategy {
        match &self.source {
            Source::Live(reader) => reader.strategy,
            Source::Complete(_) => Strategy::Decode,
        }
    }

    pub(super) fn update_stream_loading(&mut self, loading: Loading) {
        if let Source::Live(reader) = &mut self.source
            && reader.strategy == Strategy::Stream
        {
            reader.set_loop_limit(loading);
        }
    }

    /// Prepare stereo samples around a song time. The optional range clips reads to a half-open loop.
    /// Calls may read more packets or seek. Keep them off the audio device callback.
    ///
    /// # Errors
    ///
    /// Returns a decode or seek error for unreadable parts of the recording.
    pub fn window(&mut self, seconds: f64, bounds: Range<f64>) -> Result<Window<'_>> {
        let rate = f64::from(self.rate().get());
        if !seconds.is_finite() || seconds < 0.0 || !bounds.contains(&seconds) {
            return Ok(Window { first: 0, frames: &[] });
        }
        let at = (seconds * rate) as usize;
        // A completed scan replaces only the source. Absolute positions keep the
        // current loop and both active time-stretch grains valid across the switch.
        if let Source::Live(reader) = &self.source
            && reader.strategy == Strategy::Stream
            && let Some(samples) = reader.recording.as_ref().and_then(|music| music.ready())
        {
            self.source = Source::Complete(samples.clone());
        }
        if self.duration().is_some_and(|end| seconds >= end) || at > usize::MAX - MAX_PACKET_SAMPLES * 2 {
            return Ok(Window { first: 0, frames: &[] });
        }
        // Compare the candidate's time in seconds. Multiplying i / rate by
        // rate can land on either side of i, and ceil would move a loop edge.
        let boundary = |time: f64| {
            let frame = (time * rate) as usize;
            frame.saturating_add(usize::from(frame as f64 / rate < time))
        };
        let low = boundary(bounds.start);
        let high = boundary(bounds.end);
        let (first, frames) = match &mut self.source {
            Source::Live(reader) => {
                reader.fill(at, low..high)?;
                (reader.first, reader.pcm.as_slice())
            }
            Source::Complete(samples) => (0, samples.as_slice()),
        };
        let left = low.saturating_sub(first).min(frames.len());
        let right = high.saturating_sub(first).min(frames.len()).max(left);
        Ok(Window {
            first: first + left,
            frames: &frames[left..right],
        })
    }
}

impl Reader {
    fn new(stream: Stream, strategy: Strategy, cache: Option<Cache>) -> Self {
        Self {
            recording: None,
            loop_frames: Self::minimum_loop_frames(stream.rate),
            last_low: 0,
            stream,
            pcm: Vec::new(),
            first: 0,
            strategy,
            cache,
            cursor: 0,
            decoded_end: None,
        }
    }

    fn minimum_loop_frames(rate: NonZeroU32) -> usize {
        (Limits::default().chunk_seconds * f64::from(rate.get())).ceil() as usize
    }

    // Auto can retain a short loop in the sliding window as its packets arrive.
    // Explicit streaming and fallback modes only retain a single chunk.
    fn set_loop_limit(&mut self, loading: Loading) {
        let rate = self.stream.rate;
        let mut limit = Self::minimum_loop_frames(rate);
        if loading.strategy.is_none() {
            let short = (Limits::default().decode_seconds * f64::from(rate.get())) as usize;
            limit = limit.max(short.min(loading.budget / size_of::<Stereo>()));
        }
        if limit < self.loop_frames && self.pcm.capacity() > limit {
            // A complete loop may keep hitting the fast path forever. Trim now,
            // retaining the last requested overlap and as much lookahead as fits.
            // Leave the packet cursor at its real position for the next refill.
            let excess = self.pcm.len().saturating_sub(limit);
            let offset = self.last_low.saturating_sub(self.first).min(excess);
            // Truncate first so draining the prefix moves only samples we keep.
            self.pcm.truncate(offset + limit);
            self.pcm.drain(..offset);
            self.first += offset;
            self.pcm.shrink_to(limit);
        }
        self.loop_frames = limit;
    }

    fn streaming(stream: Stream, budget: Option<usize>) -> Self {
        let cache = budget.and_then(|bytes| Cache::new(stream.rate, bytes));
        let strategy = if cache.is_some() {
            Strategy::Chunks
        } else {
            Strategy::Stream
        };
        Self::new(stream, strategy, cache)
    }

    fn fill(&mut self, at: usize, bounds: Range<usize>) -> Result<()> {
        let rate = f64::from(self.stream.rate.get());
        let overlap = (rate * OVERLAP).ceil() as usize;
        let low = at.saturating_sub(overlap).max(bounds.start);
        self.last_low = low;
        let enough = at.saturating_add(overlap + 1).min(bounds.end);
        let next = self.first + self.pcm.len();
        if low < self.first || low > next {
            self.pcm.clear();
            self.first = low;
        } else if self.decoded_end == Some(next) || next >= enough {
            return Ok(());
        } else if self.strategy != Strategy::Decode && low > self.first {
            // A short loop is itself the sliding window. Keep A once reached, without
            // forcing a cold seek in the middle to decode the section before it.
            let keep = if bounds.len() <= self.loop_frames {
                bounds.start.max(self.first)
            } else {
                low
            };
            self.pcm.drain(..keep - self.first);
            self.first = keep;
        }
        let ahead = overlap + (rate * REFILL).ceil() as usize;
        let goal = at.saturating_add(ahead).min(bounds.end);
        if let Some(cache) = &mut self.cache {
            cache.append(self.first + self.pcm.len()..goal, &mut self.pcm);
            let next = self.first + self.pcm.len();
            if self.decoded_end == Some(next) || next >= enough {
                return Ok(());
            }
        }
        let kept = self.pcm.len();
        if self.first + kept != self.cursor {
            self.stream.seek(self.first + kept)?;
        }
        while self.strategy == Strategy::Decode || self.first + self.pcm.len() < goal {
            let Some(start) = self.stream.next()? else {
                self.decoded_end = Some(self.first + self.pcm.len());
                self.stream.length = self.decoded_end;
                break;
            };
            let next = self.first + self.pcm.len();
            if start > next {
                ensure!(start - next <= rate as usize, "discontinuity in audio timestamps");
                self.pcm.resize(start - self.first, [0.0; 2]);
            }
            let discard = next.saturating_sub(start).min(self.stream.packet.len());
            self.pcm.extend_from_slice(&self.stream.packet[discard..]);
            // A malformed recording may be much longer than its header claims.
            if self.strategy == Strategy::Decode && self.pcm.len() as f64 > Limits::default().decode_seconds * rate {
                self.strategy = Strategy::Stream;
                self.stream.length = None;
            }
        }
        self.cursor = self.first + self.pcm.len();
        if let Some(cache) = &mut self.cache
            && cache.save(self.first + kept, &self.pcm[kept..]).is_err()
        {
            // Do not lose the music if the optional cache could not grow.
            if let Some(recording) = self.recording.take() {
                recording.failed();
            }
            self.cache = None;
            self.strategy = Strategy::Stream;
        }
        Ok(())
    }
}
