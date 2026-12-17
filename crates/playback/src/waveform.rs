//! A summary of decoded audio for drawing its waveform along the timeline at any zoom.

use crate::PlaybackError;

/// How many audio frames each block of a [`Waveform`] sums up. Peaks are exact to this many frames, about 1.3 ms at
/// 48 kHz, finer than a pixel at any zoom a timeline shows.
pub const WAVEFORM_BLOCK: usize = 64;

/// How many blocks a coarse block of a [`Waveform`] sums up, so that a whole song drawn in a few hundred pixels reads
/// a few thousand summaries rather than a hundred thousand.
const COARSE: usize = 64;

/// The lowest and highest sample in a stretch of audio, from -1 to 1 for audio that does not clip.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Peak {
    /// The lowest sample.
    pub min: f32,
    /// The highest sample.
    pub max: f32,
}

impl Peak {
    fn merge(self, other: Self) -> Self {
        Self {
            min: self.min.min(other.min),
            max: self.max.max(other.max),
        }
    }
}

/// The waveform of a song's audio, kept as the [`Peak`] of every block of [`WAVEFORM_BLOCK`] frames over all its
/// channels, so that drawing it along the timeline at any zoom reads only these summaries, as VISION's progress bar
/// and editor timeline need. Decoding the audio is the host's: a browser decodes it with the Web Audio API.
///
/// ```
/// use urg_playback::Waveform;
///
/// // One second of a 1 Hz sine at 1000 frames a second.
/// let samples: Vec<f32> = (0..1000).map(|frame| (frame as f32 / 1000.0 * std::f32::consts::TAU).sin()).collect();
/// let waveform = Waveform::new(&samples, 1, 1000.0).unwrap();
/// assert_eq!(waveform.duration(), 1.0);
/// let halves = waveform.peaks(0.0, 1.0, 2);
/// // Each half reaches a few frames into the other, to whole blocks of 64 frames.
/// assert!(halves[0].max > 0.99 && halves[0].min > -0.1);
/// assert!(halves[1].min < -0.99 && halves[1].max < 0.5);
/// ```
#[derive(Debug, Clone, PartialEq)]
pub struct Waveform {
    sample_rate: f64,
    frames: usize,
    blocks: Vec<Peak>,
    coarse: Vec<Peak>,
}

impl Waveform {
    /// The waveform of `samples`, interleaved over `channels` channels, at `sample_rate` frames a second. Samples
    /// that are not numbers are left out. A last frame with fewer than `channels` samples is dropped.
    ///
    /// # Errors
    ///
    /// Returns [`PlaybackError::InvalidAudio`] for no channels or a sample rate that is not a finite number above
    /// zero.
    pub fn new(samples: &[f32], channels: usize, sample_rate: f64) -> Result<Self, PlaybackError> {
        if channels == 0 || !sample_rate.is_finite() || sample_rate <= 0.0 {
            return Err(PlaybackError::InvalidAudio { channels, sample_rate });
        }
        let frames = samples.len() / channels;
        let samples = &samples[..frames * channels];
        let blocks: Vec<Peak> = samples
            .chunks(WAVEFORM_BLOCK * channels)
            .map(|block| {
                let mut peak = Peak {
                    min: f32::INFINITY,
                    max: f32::NEG_INFINITY,
                };
                for &sample in block.iter().filter(|sample| !sample.is_nan()) {
                    peak.min = peak.min.min(sample);
                    peak.max = peak.max.max(sample);
                }
                if peak.min > peak.max { Peak::default() } else { peak }
            })
            .collect();
        let coarse = blocks
            .chunks(COARSE)
            .map(|chunk| chunk.iter().copied().reduce(Peak::merge).unwrap_or_default())
            .collect();
        Ok(Self {
            sample_rate,
            frames,
            blocks,
            coarse,
        })
    }

    /// How long the audio lasts, in seconds.
    pub fn duration(&self) -> f64 {
        self.frames as f64 / self.sample_rate
    }

    /// The peaks of `buckets` equal stretches from `start` to `end` seconds, one for each pixel column of a
    /// timeline, say. A stretch outside the audio is silent, and one narrower than a block takes the peak of the
    /// block it starts in. No buckets, or an `end` not after `start`, give none.
    pub fn peaks(&self, start: f64, end: f64, buckets: usize) -> Vec<Peak> {
        if buckets == 0 || !start.is_finite() || !end.is_finite() || end <= start {
            return Vec::new();
        }
        let width = (end - start) / buckets as f64;
        (0..buckets)
            .map(|bucket| {
                let from = start + width * bucket as f64;
                self.stretch(from, from + width)
            })
            .collect()
    }

    /// The peak from `from` to `to` seconds.
    fn stretch(&self, from: f64, to: f64) -> Peak {
        let block_of = |seconds: f64| {
            let frame = (seconds * self.sample_rate).max(0.0);
            // Saturating: a time past the end only needs to land past the last block.
            (frame / WAVEFORM_BLOCK as f64).min(self.blocks.len() as f64)
        };
        let (first, last) = (block_of(from).floor() as usize, block_of(to).ceil() as usize);
        if to <= 0.0 || from * self.sample_rate >= self.frames as f64 {
            return Peak::default();
        }
        let last = last.max(first + 1).min(self.blocks.len());
        let mut peak: Option<Peak> = None;
        let mut block = first;
        while block < last {
            let (summary, step) = if block % COARSE == 0 && block + COARSE <= last {
                (self.coarse[block / COARSE], COARSE)
            } else {
                (self.blocks[block], 1)
            };
            peak = Some(peak.map_or(summary, |peak| peak.merge(summary)));
            block += step;
        }
        peak.unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    #[test]
    fn channels_are_summed_up_together() {
        // Left rises from 0, right falls from 0, at 8 frames a second.
        let samples: Vec<f32> = (0..8)
            .flat_map(|frame| [frame as f32 / 10.0, -(frame as f32) / 10.0])
            .collect();
        let waveform = Waveform::new(&samples, 2, 8.0).unwrap();
        assert_eq!(waveform.duration(), 1.0);
        let whole = waveform.peaks(0.0, 1.0, 1);
        assert_eq!(whole, [Peak { min: -0.7, max: 0.7 }]);
    }

    #[test]
    fn stretches_outside_the_audio_are_silent() {
        let samples = vec![0.5; WAVEFORM_BLOCK * 3];
        let waveform = Waveform::new(&samples, 1, WAVEFORM_BLOCK as f64).unwrap();
        let peaks = waveform.peaks(-2.0, 5.0, 7);
        let loud = Peak { min: 0.5, max: 0.5 };
        assert_eq!(
            peaks,
            [
                Peak::default(),
                Peak::default(),
                loud,
                loud,
                loud,
                Peak::default(),
                Peak::default()
            ]
        );
        // Narrower than a block: the block it starts in.
        assert_eq!(waveform.peaks(1.5, 1.500_001, 1), [loud]);
        assert!(waveform.peaks(1.0, 1.0, 3).is_empty());
        // Past the last frame, even inside the last block's span.
        let short = Waveform::new(&[0.5, -0.5], 1, 2.0).unwrap();
        assert_eq!(
            short.peaks(0.0, 2.0, 2),
            [Peak { min: -0.5, max: 0.5 }, Peak::default()]
        );
        assert!(waveform.peaks(0.0, 1.0, 0).is_empty());
        assert!(waveform.peaks(f64::NAN, 1.0, 2).is_empty());
    }

    #[test]
    fn bad_samples_and_settings() {
        assert!(matches!(
            Waveform::new(&[0.0], 0, 44_100.0),
            Err(PlaybackError::InvalidAudio { .. })
        ));
        assert!(matches!(
            Waveform::new(&[0.0], 1, 0.0),
            Err(PlaybackError::InvalidAudio { .. })
        ));
        assert!(matches!(
            Waveform::new(&[0.0], 1, f64::NAN),
            Err(PlaybackError::InvalidAudio { .. })
        ));
        let waveform = Waveform::new(&[f32::NAN, 0.25, f32::NAN], 2, 1.0).unwrap();
        // The half frame at the end is dropped, and the NaN left out.
        assert_eq!(waveform.duration(), 1.0);
        assert_eq!(waveform.peaks(0.0, 1.0, 1), [Peak { min: 0.25, max: 0.25 }]);
        let silent = Waveform::new(&[f32::NAN; 4], 1, 4.0).unwrap();
        assert_eq!(silent.peaks(0.0, 1.0, 1), [Peak::default()]);
        assert_eq!(
            Waveform::new(&[], 1, 48_000.0).unwrap().peaks(0.0, 1.0, 2),
            [Peak::default(); 2]
        );
    }

    proptest! {
        #[test]
        fn coarse_summaries_match_reading_every_block(
            samples in prop::collection::vec(-1.0f32..1.0, 1..20_000),
            start in -1.0f64..3.0,
            length in 0.001f64..3.0,
            buckets in 1usize..40,
        ) {
            let rate = 8_000.0;
            let waveform = Waveform::new(&samples, 1, rate).unwrap();
            let peaks = waveform.peaks(start, start + length, buckets);
            prop_assert_eq!(peaks.len(), buckets);
            let width = length / buckets as f64;
            for (bucket, peak) in peaks.iter().enumerate() {
                let from = start + width * bucket as f64;
                let to = from + width;
                let first = ((from * rate).max(0.0) / WAVEFORM_BLOCK as f64).floor() as usize;
                let last = ((to * rate).max(0.0) / WAVEFORM_BLOCK as f64).ceil() as usize;
                let blocks = waveform.blocks.len();
                let expected = if to <= 0.0 || from * rate >= samples.len() as f64 {
                    Peak::default()
                } else {
                    waveform.blocks[first..last.max(first + 1).min(blocks)]
                        .iter()
                        .copied()
                        .reduce(Peak::merge)
                        .unwrap()
                };
                prop_assert_eq!(*peak, expected);
                prop_assert!(peak.min >= -1.0 && peak.max <= 1.0);
            }
        }
    }
}
