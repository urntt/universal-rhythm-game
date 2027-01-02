//! The two hosts measure the same sound after gapless edits and timestamp correction.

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
use urg_audio::analysis::{BUCKET_SAMPLES, Peak};
use urg_audio::loading::Limits;
use urg_audio::loudness::{LoudnessMeter, TrackLevel};
use urg_audio::stretch::Stereo;

/// Highest sample rate accepted by the music decoder and desktop mixer.
pub const MAX_SAMPLE_RATE: u32 = 384_000;

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Work {
    pub(crate) seeks: usize,
    pub(crate) frames: usize,
}

const PREROLL: f64 = 0.25;
const MAX_CHANNELS: usize = 32;
pub(crate) const MAX_PACKET_SAMPLES: usize = 4 * 1024 * 1024;

pub(crate) struct Stream {
    source: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    id: u32,
    base: TimeBase,
    start: u64,
    pub(crate) rate: NonZeroU32,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) length: Option<usize>,
    media: Range<usize>,
    skip_intro: bool,
    mono: bool,
    pub(crate) packet: Vec<Stereo>,
    #[cfg(test)]
    pub(crate) work: Work,
}

/// The samples of an AAC track that its MP4 edit list presents, when Symphonia neither applies the edit itself nor
/// compensates for the encoder's delay and padding in another way, so that the edit is never applied twice.
pub(crate) fn mp4_edit(bytes: &[u8], track: u32, params: &CodecParameters, rate: NonZeroU32) -> Option<Range<usize>> {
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
    pub(crate) fn open(bytes: Arc<[u8]>) -> Result<Self> {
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
        #[cfg(not(target_arch = "wasm32"))]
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
            #[cfg(not(target_arch = "wasm32"))]
            length,
            skip_intro: media.start as f64 > PREROLL * f64::from(rate.get()),
            media,
            packet: Vec::new(),
            mono: false,
            #[cfg(test)]
            work: Work::default(),
        })
    }

    pub(crate) fn seek(&mut self, first: usize) -> Result<()> {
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

    pub(crate) fn next(&mut self) -> Result<Option<usize>> {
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
            self.mono = channels == 1;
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

pub(crate) struct Analysis {
    pub(crate) level: Option<TrackLevel>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) waveform: urg_audio::analysis::Waveform,
}

// Measure exactly the region used by playback, including silence for gaps and excluding
// overlapped packets. Cancellation must never publish the level of only the beginning.
pub(crate) fn scan(
    bytes: Arc<[u8]>,
    cancelled: impl Fn() -> bool,
    mut retain: impl FnMut(usize, &[Stereo]),
) -> Result<Option<Analysis>> {
    let mut stream = Stream::open(bytes)?;
    let mut meter = LoudnessMeter::new(stream.rate.get());
    #[cfg(not(target_arch = "wasm32"))]
    let mut builder = urg_audio::analysis::WaveformBuilder::new(2, stream.rate.get());
    let mut next = 0;
    #[cfg(not(target_arch = "wasm32"))]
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
            if let Some(meter) = &mut meter {
                for _ in 0..count {
                    meter.push([0.0, 0.0]);
                }
            }
            #[cfg(not(target_arch = "wasm32"))]
            builder.push(&silence[..count * 2]);
            gap -= count;
        }
        let discard = next.saturating_sub(start).min(stream.packet.len());
        retain(next.max(start), &stream.packet[discard..]);
        if let Some(meter) = &mut meter {
            for &[l, r] in &stream.packet[discard..] {
                meter.push([l, if stream.mono { 0.0 } else { r }]);
            }
        }
        #[cfg(not(target_arch = "wasm32"))]
        builder.push(stream.packet[discard..].as_flattened());
        next = next.max(start).saturating_add(stream.packet.len() - discard);
        ensure!(next <= max, "waveform exceeds analysis budget");
    }
    ensure!(next > 0, "empty recording");
    Ok(Some(Analysis {
        level: meter.and_then(LoudnessMeter::finish),
        #[cfg(not(target_arch = "wasm32"))]
        waveform: builder.finish(),
    }))
}
