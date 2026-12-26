//! What a decoded sound looks like over time (D221): a waveform the editor and the progress bar can draw at any
//! zoom, as VISION's playback and timeline describe it, and the loudness, frequency bands and onsets that
//! animations can follow, as VISION's visual effects and animation allow ("跟随音量、频谱和节拍变化").
//!
//! Samples are 32-bit floats from -1 to 1, interleaved by channel, as hosts decode them. The waveform includes
//! samples from all channels. Feature extraction mixes them down to mono before measuring loudness and frequency bands.
//!
//! ```
//! use urg_audio::analysis::{Features, Waveform};
//!
//! // One second of a 1 kHz tone at half volume.
//! let rate = 48_000;
//! let tone: Vec<f32> = (0..rate)
//!     .map(|i| 0.5 * (std::f32::consts::TAU * 1000.0 * i as f32 / rate as f32).sin())
//!     .collect();
//! let waveform = Waveform::new(&tone, 1, rate);
//! let columns = waveform.columns(0.0, 1.0, 10);
//! assert_eq!(columns.len(), 10);
//! assert!((columns[3].max - 0.5).abs() < 0.01);
//! let features = Features::new(&tone, 1, rate);
//! let middle = features.at(0.5);
//! assert!(middle.mid > middle.low && middle.mid > middle.high);
//! ```

use serde::Serialize;

/// Samples in each bucket of a waveform's finest level.
pub const BUCKET_SAMPLES: usize = 256;

/// How many buckets of one level make one bucket of the next, coarser level.
pub const LEVEL_FACTOR: usize = 4;

/// Samples in each analysis window, about 43 ms at 48 kHz: long enough to tell bass from treble.
pub const WINDOW: usize = 2048;

/// Samples between the starts of two analysis windows, about 11 ms at 48 kHz.
pub const HOP: usize = 512;

#[expect(clippy::cast_precision_loss, reason = "a small constant")]
const HOP_FRAMES: f64 = HOP as f64;

/// The quietest level reported, in decibels relative to full scale. Silence reads as this.
pub const FLOOR_DB: f32 = -90.0;

/// The upper edge of the low band, in hertz: bass and kick drums.
pub const LOW_BAND_HZ: f32 = 250.0;

/// The upper edge of the middle band, in hertz: voices and most instruments. The high band holds the rest.
pub const MID_BAND_HZ: f32 = 4000.0;

/// The smallest gap between two onsets that [`Features::onsets`] reports, in seconds.
pub const MIN_ONSET_GAP: f64 = 0.05;

/// How many samples before a sharp sound starts its onset strength peaks: the window centred there is the first that
/// takes in enough of it. Measured on clicks at 44.1, 48 and 96 kHz; [`Features::tempo`] moves its beats later by
/// this much.
const ONSET_LEAD_SAMPLES: f64 = 244.0;

/// The lowest, highest and root-mean-square sample of a stretch of sound.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Peak {
    /// The lowest sample.
    pub min: f32,
    /// The highest sample.
    pub max: f32,
    /// The root mean square, a measure of how loud the stretch sounds.
    pub rms: f32,
}

// The last bucket of every level can be short. Sum its energy using
// the frames it actually represents, also when combining zoom levels.
#[derive(Default)]
struct PeakSum {
    min: f32,
    max: f32,
    squares: f64,
    frames: usize,
}

impl PeakSum {
    fn add(&mut self, peak: Peak, frames: usize) {
        if self.frames == 0 {
            self.min = peak.min;
            self.max = peak.max;
        } else {
            self.min = self.min.min(peak.min);
            self.max = self.max.max(peak.max);
        }
        // Double precision keeps even the square of f32::MAX finite.
        #[expect(clippy::cast_precision_loss, reason = "sound lengths are far below 2^52 frames")]
        let weight = frames as f64;
        self.squares += f64::from(peak.rms).powi(2) * weight;
        self.frames += frames;
    }

    fn finish(self) -> Peak {
        if self.frames == 0 {
            return Peak::default();
        }
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "a root mean square is no larger than the largest sample"
        )]
        let rms = (self.squares / self.frames as f64).sqrt() as f32;
        Peak {
            min: self.min,
            max: self.max,
            rms,
        }
    }
}

/// A waveform kept at several levels of detail, so drawing any stretch at any width reads only a few buckets.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Waveform {
    sample_rate: u32,
    frames: usize,
    /// Level 0 has a bucket for every [`BUCKET_SAMPLES`] frames; each next level is [`LEVEL_FACTOR`] times coarser.
    levels: Vec<Vec<Peak>>,
}

/// Accumulate a waveform from decoder packets without retaining the original recording.
/// Only the peak summaries and an unfinished bucket are kept. Packet boundaries may split a frame.
pub struct WaveformBuilder {
    sample_rate: u32,
    channels: usize,
    peaks: Vec<Peak>,
    pending: Vec<f32>,
}

impl WaveformBuilder {
    /// Start an empty recording. Zero channels or sample rate are treated as one, as for [`Waveform::new`].
    pub fn new(channels: u16, sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(1),
            channels: usize::from(channels.max(1)),
            peaks: Vec::new(),
            pending: Vec::new(),
        }
    }

    /// Append interleaved samples. Non-finite values contribute silence.
    pub fn push(&mut self, mut samples: &[f32]) {
        let size = BUCKET_SAMPLES * self.channels;
        if !self.pending.is_empty() {
            let count = samples.len().min(size - self.pending.len());
            self.pending.extend_from_slice(&samples[..count]);
            samples = &samples[count..];
            if self.pending.len() == size {
                self.peaks.push(Self::peak(&self.pending));
                self.pending.clear();
            }
        }
        let chunks = samples.chunks_exact(size);
        self.pending.extend_from_slice(chunks.remainder());
        self.peaks.extend(chunks.map(Self::peak));
    }

    fn peak(bucket: &[f32]) -> Peak {
        let finite = bucket
            .iter()
            .copied()
            .map(|sample| if sample.is_finite() { sample } else { 0.0 });
        let (mut min, mut max, mut squares) = (f32::INFINITY, f32::NEG_INFINITY, 0.0_f64);
        for sample in finite {
            min = min.min(sample);
            max = max.max(sample);
            squares += f64::from(sample).powi(2);
        }
        #[expect(
            clippy::cast_precision_loss,
            clippy::cast_possible_truncation,
            reason = "bucket sizes are small, and a root mean square is no larger than the largest sample"
        )]
        let rms = (squares / bucket.len() as f64).sqrt() as f32;
        Peak { min, max, rms }
    }

    /// Summarize the final partial bucket and build the zoom levels. Discard only an incomplete frame.
    pub fn finish(mut self) -> Waveform {
        let leftover = self.pending.len() / self.channels;
        let frames = self.peaks.len() * BUCKET_SAMPLES + leftover;
        if leftover != 0 {
            self.peaks.push(Self::peak(&self.pending[..leftover * self.channels]));
        }
        let mut levels = vec![self.peaks];
        let mut width = BUCKET_SAMPLES;
        while let Some(level) = levels.last().filter(|level| level.len() > 1) {
            let mut remaining = frames;
            let next = level
                .chunks(LEVEL_FACTOR)
                .map(|group| {
                    let mut sum = PeakSum::default();
                    for &peak in group {
                        let count = width.min(remaining);
                        sum.add(peak, count);
                        remaining -= count;
                    }
                    sum.finish()
                })
                .collect();
            levels.push(next);
            width = width.saturating_mul(LEVEL_FACTOR);
        }
        Waveform {
            sample_rate: self.sample_rate,
            frames,
            levels,
        }
    }
}

impl Waveform {
    /// Builds the waveform of `samples`, interleaved over `channels` channels at `sample_rate` frames a second. A
    /// bucket takes the lowest and highest sample of any channel.
    pub fn new(samples: &[f32], channels: u16, sample_rate: u32) -> Self {
        let mut builder = WaveformBuilder::new(channels, sample_rate);
        builder.push(samples);
        builder.finish()
    }

    /// The length of the sound in seconds.
    pub fn duration(&self) -> f64 {
        #[expect(clippy::cast_precision_loss, reason = "sound lengths are far below 2^52 frames")]
        let frames = self.frames as f64;
        frames / f64::from(self.sample_rate)
    }

    /// The waveform from `start` to `end` seconds as `columns` peaks, one for each column of a drawing. Columns
    /// outside the sound are silent. Each column covers the finest buckets intersecting its half-open time
    /// range, so columns narrower than a bucket can share the same peak.
    pub fn columns(&self, start: f64, end: f64, columns: usize) -> Vec<Peak> {
        if columns == 0 || !start.is_finite() || !end.is_finite() || end <= start {
            return vec![Peak::default(); columns];
        }
        // Cancellation at the end of pre-roll can magnify the relative error near time zero.
        let rate = f64::from(self.sample_rate);
        let tolerance = 4.0 * f64::EPSILON * start.abs().max(end.abs()) * rate;
        #[expect(clippy::cast_precision_loss, reason = "frame and column counts are far below 2^52")]
        let edge = |column: usize| {
            let seconds = start + (end - start) * (column as f64 / columns as f64);
            let frame = (seconds * rate).clamp(0.0, self.frames as f64);
            // Remove round-off near exact frame boundaries before rounding out to whole buckets.
            let nearest = frame.round();
            let snapped = if (frame - nearest).abs() <= tolerance {
                nearest
            } else {
                frame
            };
            snapped / BUCKET_SAMPLES as f64
        };
        let mut left = edge(0);
        (1..=columns)
            .map(|column| {
                let right = edge(column);
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "clamped to the sound before converting to buckets"
                )]
                let peak = if left < right {
                    self.summarize(left.floor() as usize, right.ceil() as usize)
                } else {
                    Peak::default()
                };
                left = right;
                peak
            })
            .collect()
    }

    // Consume the two unaligned edges at each level. Only whole groups
    // remain for the coarser level, so no peaks bleed across a column
    // boundary and even a long recording takes logarithmic work per column.
    fn summarize(&self, mut first: usize, mut end: usize) -> Peak {
        let mut sum = PeakSum::default();
        let mut width = BUCKET_SAMPLES;
        for level in &self.levels {
            let mut take = |i: usize| sum.add(level[i], width.min(self.frames - i * width));
            while first < end && !first.is_multiple_of(LEVEL_FACTOR) {
                take(first);
                first += 1;
            }
            while first < end && !end.is_multiple_of(LEVEL_FACTOR) {
                end -= 1;
                take(end);
            }
            if first == end {
                break;
            }
            first /= LEVEL_FACTOR;
            end /= LEVEL_FACTOR;
            width *= LEVEL_FACTOR;
        }
        sum.finish()
    }
}

/// How the sound is at one moment, from one analysis window.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize)]
pub struct Frame {
    /// The loudness as the window's root mean square, in decibels relative to full scale, no lower than
    /// [`FLOOR_DB`].
    pub loudness: f32,
    /// The energy below [`LOW_BAND_HZ`], in decibels relative to a full-scale sine, no lower than [`FLOOR_DB`].
    pub low: f32,
    /// The energy from [`LOW_BAND_HZ`] to [`MID_BAND_HZ`], in decibels.
    pub mid: f32,
    /// The energy above [`MID_BAND_HZ`], in decibels.
    pub high: f32,
    /// How much new sound starts here, from 0 to 1, where 1 is the strongest start in the whole sound.
    pub onset: f32,
}

/// A level in decibels as a share from 0 at `floor` up to 1 at full scale, for driving an animation.
pub fn level(decibels: f32, floor: f32) -> f32 {
    if floor >= 0.0 || !decibels.is_finite() {
        return 0.0;
    }
    ((decibels - floor) / -floor).clamp(0.0, 1.0)
}

/// The loudness, bands and onsets of a sound, one [`Frame`] every [`HOP`] samples.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Features {
    /// Seconds between two frames.
    pub hop_seconds: f64,
    /// Seconds from the start of the sound to the middle of the first window.
    pub first_seconds: f64,
    /// The frames, in order.
    pub frames: Vec<Frame>,
}

impl Features {
    /// Works out the features of `samples`, interleaved over `channels` channels at `sample_rate` frames a second.
    /// Samples beyond -1 to 1 are clipped, as an output device clips them, and samples that aren't numbers are
    /// silence, so every feature is a finite number.
    pub fn new(samples: &[f32], channels: u16, sample_rate: u32) -> Self {
        let channels = usize::from(channels.max(1));
        let sample_rate = sample_rate.max(1);
        #[expect(clippy::cast_precision_loss, reason = "channel counts are small")]
        let scale = 1.0 / channels as f32;
        let mono: Vec<f32> = samples
            .chunks_exact(channels)
            .map(|frame| {
                frame
                    .iter()
                    .map(|sample| {
                        if sample.is_finite() {
                            sample.clamp(-1.0, 1.0)
                        } else {
                            0.0
                        }
                    })
                    .sum::<f32>()
                    * scale
            })
            .collect();
        let rate = f64::from(sample_rate);
        #[expect(clippy::cast_precision_loss, reason = "window sizes are small")]
        let (hop_seconds, first_seconds) = (HOP as f64 / rate, (WINDOW / 2) as f64 / rate);
        let window: Vec<f32> = (0..WINDOW)
            .map(|i| {
                #[expect(clippy::cast_precision_loss, reason = "window sizes are small")]
                let phase = std::f32::consts::TAU * i as f32 / WINDOW as f32;
                0.5 - 0.5 * phase.cos()
            })
            .collect();
        // By Parseval's theorem a full-scale sine through the Hann window puts 3 * WINDOW^2 / 32 of power into the
        // positive bins, wherever its frequency falls between them; that power reads as 0 dB.
        #[expect(clippy::cast_precision_loss, reason = "window sizes are small")]
        let reference = 3.0 * (WINDOW as f32).powi(2) / 32.0;
        #[expect(clippy::cast_precision_loss, reason = "sample rates are far below 2^24")]
        let bin_hz = sample_rate as f32 / WINDOW as f32;
        let band = |hz: f32| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a small positive bin"
            )]
            let bin = (hz / bin_hz).ceil() as usize;
            bin.min(WINDOW / 2 + 1)
        };
        let (low_end, mid_end) = (band(LOW_BAND_HZ).max(1), band(MID_BAND_HZ));
        let decibels = |power: f32| (10.0 * power.log10()).max(FLOOR_DB);
        let count = mono.len().div_ceil(HOP);
        let mut frames = Vec::with_capacity(count);
        let mut fluxes = Vec::with_capacity(count);
        let mut previous = vec![0.0_f32; WINDOW / 2 + 1];
        let mut buffer = vec![(0.0_f32, 0.0_f32); WINDOW];
        for index in 0..count {
            let start = index * HOP;
            let mut squares = 0.0;
            for (offset, slot) in buffer.iter_mut().enumerate() {
                let sample = mono.get(start + offset).copied().unwrap_or(0.0);
                squares += sample * sample;
                *slot = (sample * window[offset], 0.0);
            }
            fft(&mut buffer);
            let mut powers = [0.0_f32; 3];
            let mut flux = 0.0;
            for (bin, (re, im)) in buffer[..=WINDOW / 2].iter().enumerate() {
                let power = re * re + im * im;
                let slot = if bin < low_end {
                    0
                } else if bin < mid_end {
                    1
                } else {
                    2
                };
                if bin > 0 {
                    powers[slot] += power;
                }
                // Spectral flux on compressed magnitudes: how much louder each frequency got.
                let magnitude = (1.0 + 100.0 * power.sqrt() / WINDOW as f32).ln();
                flux += (magnitude - previous[bin]).max(0.0);
                previous[bin] = magnitude;
            }
            #[expect(clippy::cast_precision_loss, reason = "window sizes are small")]
            let loudness = decibels(squares / WINDOW as f32);
            frames.push(Frame {
                loudness,
                low: decibels(powers[0] / reference),
                mid: decibels(powers[1] / reference),
                high: decibels(powers[2] / reference),
                onset: 0.0,
            });
            fluxes.push(flux);
        }
        let strongest = fluxes.iter().copied().fold(0.0_f32, f32::max);
        if strongest > 0.0 {
            for (frame, flux) in frames.iter_mut().zip(fluxes) {
                frame.onset = flux / strongest;
            }
        }
        Self {
            hop_seconds,
            first_seconds,
            frames,
        }
    }

    /// The features at `seconds`, between the two nearest frames. Before the first frame and after the last, the
    /// nearest frame.
    pub fn at(&self, seconds: f64) -> Frame {
        let (Some(first), Some(last)) = (self.frames.first(), self.frames.last()) else {
            return Frame {
                loudness: FLOOR_DB,
                low: FLOOR_DB,
                mid: FLOOR_DB,
                high: FLOOR_DB,
                onset: 0.0,
            };
        };
        let position = (seconds - self.first_seconds) / self.hop_seconds;
        if position.is_nan() || position <= 0.0 {
            return *first;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "positive and clamped"
        )]
        let index = position.floor() as usize;
        if index + 1 >= self.frames.len() {
            return *last;
        }
        #[expect(clippy::cast_possible_truncation, reason = "a fraction from 0 to 1")]
        let fraction = (position - position.floor()) as f32;
        let (a, b) = (self.frames[index], self.frames[index + 1]);
        let mix = |x: f32, y: f32| x + (y - x) * fraction;
        Frame {
            loudness: mix(a.loudness, b.loudness),
            low: mix(a.low, b.low),
            mid: mix(a.mid, b.mid),
            high: mix(a.high, b.high),
            onset: mix(a.onset, b.onset),
        }
    }

    /// The times, in seconds, where new sound starts at least `threshold` strongly (0 to 1): frames whose onset is
    /// the highest within [`MIN_ONSET_GAP`] either side, and higher than the average around them. Useful to snap
    /// effects to the music, or to suggest where notes might go.
    pub fn onsets(&self, threshold: f32) -> Vec<f64> {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a small positive count"
        )]
        let reach = ((MIN_ONSET_GAP / self.hop_seconds).ceil() as usize).max(1);
        let around = reach * 4;
        let mut times: Vec<f64> = Vec::new();
        for (index, frame) in self.frames.iter().enumerate() {
            if frame.onset < threshold || frame.onset <= 0.0 {
                continue;
            }
            let near = &self.frames[index.saturating_sub(reach)..(index + reach + 1).min(self.frames.len())];
            if near.iter().any(|other| other.onset > frame.onset) {
                continue;
            }
            let wide = &self.frames[index.saturating_sub(around)..(index + around + 1).min(self.frames.len())];
            #[expect(clippy::cast_precision_loss, reason = "frame counts are small")]
            let average = wide.iter().map(|other| other.onset).sum::<f32>() / wide.len() as f32;
            if frame.onset <= average {
                continue;
            }
            #[expect(clippy::cast_precision_loss, reason = "frame counts are far below 2^52")]
            let time = self.first_seconds + self.hop_seconds * index as f64;
            // Equal peaks next to each other count once.
            if times.last().is_none_or(|last| time - last >= MIN_ONSET_GAP) {
                times.push(time);
            }
        }
        times
    }
}

/// The fewest beats of the slowest tempo searched that [`Features::tempo`] needs to hear before it names a tempo.
pub const MIN_TEMPO_BEATS: f64 = 8.0;

/// The steady beat heard in a stretch of music (D259), from [`Features::tempo`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Tempo {
    /// Beats a minute.
    pub bpm: f64,
    /// Seconds from the start of the sound to the first beat, from 0 up to one beat: where beat 0 would fall if the
    /// tempo held from the start.
    pub offset: f64,
    /// Seconds from the start of the sound to the first beat at or after the start of the stretch searched.
    pub first: f64,
    /// How much stronger the onsets are on the beats than on average: about 1 when there is no steady beat, and
    /// higher the clearer the beat is.
    pub strength: f64,
}

impl Features {
    /// The steady beat heard from `start` to `end` seconds, searched from `slowest` beats a minute up to (not
    /// including) twice that, or `None` when the stretch is shorter than [`MIN_TEMPO_BEATS`] beats of `slowest`,
    /// has no onsets, or the arguments are not finite and positive.
    ///
    /// The search covers one octave because a beat at 90 BPM is also a beat at 180: the onsets alone can't tell a
    /// charter's tempo from its half or double, so the range picks one, and the host can offer to halve or double
    /// it. The music is taken to keep one tempo over the stretch; for a song that changes, search each part.
    ///
    /// The autocorrelation of the onset strengths at each lag and twice it finds the period to the nearest frame, a
    /// comb of beats stepped in hundredths of a frame finds where the onsets add up most, and a straight line
    /// through the onset peaks nearest those beats, each placed between frames, gives the tempo and the first beat.
    /// On sharp clicks the beats land within about a millisecond; softer attacks peak later and can move them by a
    /// few more.
    pub fn tempo(&self, start: f64, end: f64, slowest: f64) -> Option<Tempo> {
        if !(start.is_finite() && end.is_finite() && slowest.is_finite() && slowest > 0.0 && end > start) {
            return None;
        }
        if end - start < MIN_TEMPO_BEATS * 60.0 / slowest || self.frames.is_empty() {
            return None;
        }
        let index = |seconds: f64| ((seconds - self.first_seconds) / self.hop_seconds).clamp(0.0, f64::MAX);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "positive and clamped to the frames"
        )]
        let (from, to) = (
            (index(start).ceil() as usize).min(self.frames.len()),
            ((index(end).floor() as usize).saturating_add(1)).min(self.frames.len()),
        );
        let onsets: Vec<f64> = self.frames[from..to.max(from)]
            .iter()
            .map(|frame| f64::from(frame.onset))
            .collect();
        #[expect(clippy::cast_precision_loss, reason = "frame counts are far below 2^52")]
        let count = onsets.len() as f64;
        let mean = onsets.iter().sum::<f64>() / count.max(1.0);
        if mean <= 0.0 {
            return None;
        }
        // Periods in frames: the fastest tempo has the shortest.
        let (shortest, longest) = (
            60.0 / (2.0 * slowest * self.hop_seconds),
            60.0 / (slowest * self.hop_seconds),
        );
        if longest * 4.0 > count || shortest < 1.0 {
            return None;
        }
        let centred: Vec<f64> = onsets.iter().map(|onset| onset - mean).collect();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "small positive frame counts"
        )]
        let lags = (shortest.floor() as usize).max(1)..=longest.ceil() as usize;
        let correlation = |lag: usize| {
            let pairs = centred.len() - lag;
            #[expect(clippy::cast_precision_loss, reason = "frame counts are far below 2^52")]
            let total = centred[..pairs]
                .iter()
                .zip(&centred[lag..])
                .map(|(a, b)| a * b)
                .sum::<f64>()
                / pairs as f64;
            total
        };
        let (lag, _) = lags
            // A beat with nothing on every other count, such as 90 BPM searched as 180, only correlates at twice
            // the lag.
            .map(|lag| (lag, correlation(lag) + correlation(2 * lag)))
            .filter(|(_, value)| *value > 0.0)
            .max_by(|a, b| a.1.total_cmp(&b.1))?;
        let at = |position: f64| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "a position inside the frames"
            )]
            let below = position.floor() as usize;
            let fraction = position - position.floor();
            let next = onsets.get(below + 1).copied().unwrap_or(0.0);
            onsets[below] * (1.0 - fraction) + next * fraction
        };
        let comb = |period: f64, phase: f64| {
            let (mut total, mut beats, mut position) = (0.0, 0.0, phase);
            while position <= count - 1.0 {
                total += at(position);
                beats += 1.0;
                position += period;
            }
            if beats > 0.0 { total / beats } else { 0.0 }
        };
        #[expect(clippy::cast_precision_loss, reason = "a small frame count")]
        let lag = lag as f64;
        let mut best = (0.0, lag, 0.0);
        let mut period = (lag - 1.0).max(shortest);
        while period <= (lag + 1.0).min(longest) {
            let mut phase = 0.0;
            while phase < period {
                let score = comb(period, phase);
                if score > best.0 {
                    best = (score, period, phase);
                }
                phase += 1.0;
            }
            period += 0.01;
        }
        let (score, rough_period, rough_phase) = best;
        let (period, phase) = refine(&onsets, mean, rough_period, rough_phase).unwrap_or((rough_period, rough_phase));
        let score = comb(period, phase).max(score);
        #[expect(clippy::cast_precision_loss, reason = "frame counts are far below 2^52")]
        let mut first = self.first_seconds + self.hop_seconds * (from as f64 + phase + ONSET_LEAD_SAMPLES / HOP_FRAMES);
        let seconds = period * self.hop_seconds;
        while first < start - 1e-9 {
            first += seconds;
        }
        Some(Tempo {
            bpm: 60.0 / seconds,
            offset: first.rem_euclid(seconds),
            first,
            strength: score / mean,
        })
    }
}

/// The period and phase, in frames, of a straight line through the onset peaks nearest each beat of the comb with
/// `period` and `phase`: each peak is placed between frames by the parabola through it and its neighbours, and
/// peaks more than an eighth of a beat off the first line are left out of a second. `None` with fewer than
/// [`MIN_TEMPO_BEATS`] peaks.
fn refine(onsets: &[f64], mean: f64, period: f64, phase: f64) -> Option<(f64, f64)> {
    #[expect(clippy::cast_precision_loss, reason = "frame counts are far below 2^52")]
    let last = onsets.len() as f64 - 1.0;
    let reach = period / 4.0;
    let mut peaks: Vec<(f64, f64)> = Vec::new();
    let mut beat = 0.0;
    loop {
        let expected = phase + beat * period;
        if expected > last {
            break;
        }
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "positions inside the frames"
        )]
        let (low, high) = (
            (expected - reach).ceil().max(0.0) as usize,
            ((expected + reach).floor().min(last)) as usize,
        );
        let peak = (low..=high).max_by(|a, b| onsets[*a].total_cmp(&onsets[*b]));
        if let Some(peak) = peak.filter(|peak| onsets[*peak] > mean && *peak > 0 && *peak + 1 < onsets.len()) {
            let (a, b, c) = (onsets[peak - 1], onsets[peak], onsets[peak + 1]);
            let curve = a - 2.0 * b + c;
            let shift = if curve < 0.0 {
                (0.5 * (a - c) / curve).clamp(-0.5, 0.5)
            } else {
                0.0
            };
            #[expect(clippy::cast_precision_loss, reason = "frame counts are far below 2^52")]
            peaks.push((beat, peak as f64 + shift));
        }
        beat += 1.0;
    }
    let mut line = fit(&peaks)?;
    peaks.retain(|(beat, position)| (position - (line.1 + beat * line.0)).abs() <= period / 8.0);
    line = fit(&peaks)?;
    Some(line)
}

/// The least-squares line `position = phase + beat * period` through `points` of `(beat, position)`, as
/// `(period, phase)`, or `None` with fewer than [`MIN_TEMPO_BEATS`] points or a period that isn't positive.
fn fit(points: &[(f64, f64)]) -> Option<(f64, f64)> {
    #[expect(clippy::cast_precision_loss, reason = "beat counts are far below 2^52")]
    let count = points.len() as f64;
    if count < MIN_TEMPO_BEATS {
        return None;
    }
    let (beats, positions) = points
        .iter()
        .fold((0.0, 0.0), |(b, p), (beat, position)| (b + beat, p + position));
    let (beat_mean, position_mean) = (beats / count, positions / count);
    let (mut across, mut spread) = (0.0, 0.0);
    for (beat, position) in points {
        across += (beat - beat_mean) * (position - position_mean);
        spread += (beat - beat_mean).powi(2);
    }
    let period = across / spread;
    (period.is_finite() && period > 0.0).then_some((period, position_mean - period * beat_mean))
}

/// An in-place radix-2 fast Fourier transform. `values.len()` must be a power of two.
fn fft(values: &mut [(f32, f32)]) {
    let length = values.len();
    debug_assert!(length.is_power_of_two());
    let bits = length.trailing_zeros();
    for index in 0..length {
        let reversed = index.reverse_bits() >> (usize::BITS - bits);
        if reversed > index {
            values.swap(index, reversed);
        }
    }
    let mut size = 2;
    while size <= length {
        #[expect(clippy::cast_precision_loss, reason = "window sizes are small")]
        let step = -std::f32::consts::TAU / size as f32;
        for start in (0..length).step_by(size) {
            for offset in 0..size / 2 {
                #[expect(clippy::cast_precision_loss, reason = "window sizes are small")]
                let angle = step * offset as f32;
                let (sin, cos) = angle.sin_cos();
                let (re, im) = values[start + offset + size / 2];
                let twiddled = (re * cos - im * sin, re * sin + im * cos);
                let (a_re, a_im) = values[start + offset];
                values[start + offset] = (a_re + twiddled.0, a_im + twiddled.1);
                values[start + offset + size / 2] = (a_re - twiddled.0, a_im - twiddled.1);
            }
        }
        size *= 2;
    }
}

#[cfg(test)]
mod tests;
