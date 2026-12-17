//! How to load a sound, as VISION's audio loading strategies describe them.
//!
//! Short sounds and sounds that jump around often are decoded whole, because seeking in decoded samples is instant.
//! Long music is streamed, to keep little in memory. The editor and practice decode in chunks and keep the chunks
//! they visit again, so that dragging the playhead and looping a section do not decode the same audio twice.
//!
//! ```
//! use urg_audio::loading::{Limits, Sound, Strategy, Use, choose};
//!
//! let hit = Sound { seconds: 0.3, sample_rate: 48_000, channels: 2 };
//! let song = Sound { seconds: 140.0, ..hit };
//! assert_eq!(choose(Use::Effect, &hit, &Limits::default()), Strategy::Decode);
//! assert_eq!(choose(Use::Play, &song, &Limits::default()), Strategy::Stream);
//! assert_eq!(choose(Use::Editor, &song, &Limits::default()), Strategy::Chunks);
//! ```

use std::ops::RangeInclusive;

use serde::{Deserialize, Serialize};

/// Bytes per decoded sample: 32-bit floating point.
pub const BYTES_PER_SAMPLE: u64 = 4;

/// What the sound is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Use {
    /// Hit sounds, judgement sounds and interface sounds, played many times.
    Effect,
    /// A song while playing a chart.
    Play,
    /// A song previewed in the library.
    Preview,
    /// A song or stem in the editor, where the playhead is dragged.
    Editor,
    /// A song while practising a section, which loops.
    Practice,
}

/// How to load it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Strategy {
    /// Decode the whole sound before playing it.
    Decode,
    /// Decode while playing, keeping only what is about to play.
    Stream,
    /// Decode in chunks and keep the chunks visited again.
    Chunks,
}

/// The sound, as its header describes it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Sound {
    /// Its length.
    pub seconds: f64,
    /// Samples per second per channel.
    pub sample_rate: u32,
    /// The number of channels.
    pub channels: u16,
}

impl Sound {
    /// The bytes the decoded sound holds, saturating for absurd and endless lengths, and 0 for a length that is
    /// not a positive number.
    pub fn decoded_bytes(&self) -> u64 {
        if self.seconds.is_nan() || self.seconds <= 0.0 {
            return 0;
        }
        let per_second = u64::from(self.sample_rate) * u64::from(self.channels) * BYTES_PER_SAMPLE;
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss
        )]
        let bytes = (self.seconds * per_second as f64).ceil().min(u64::MAX as f64) as u64;
        bytes
    }
}

/// Where the strategies change, which the advanced audio settings can adjust.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    /// Sounds at most this long are decoded whole whatever they are for.
    pub decode_seconds: f64,
    /// The most a sound decoded whole may hold. Larger sounds are streamed, or cached in chunks where the editor or
    /// practice needs them.
    pub decode_bytes: u64,
    /// The length of one chunk.
    pub chunk_seconds: f64,
}

impl Default for Limits {
    /// Ten seconds, 64 MiB (about three minutes of 48 kHz stereo) and two-second chunks.
    fn default() -> Self {
        Self {
            decode_seconds: 10.0,
            decode_bytes: 64 * 1024 * 1024,
            chunk_seconds: 2.0,
        }
    }
}

/// How to load `sound` for `use_`.
///
/// Anything no longer than [`Limits::decode_seconds`] is decoded whole. Otherwise effects are decoded whole,
/// songs to play or preview are streamed, and songs in the editor or practice are cached in chunks. A sound to
/// decode whole that would hold more than [`Limits::decode_bytes`] is streamed instead.
pub fn choose(use_: Use, sound: &Sound, limits: &Limits) -> Strategy {
    let is_short = sound.seconds <= limits.decode_seconds;
    let strategy = match use_ {
        _ if is_short => Strategy::Decode,
        Use::Effect => Strategy::Decode,
        Use::Play | Use::Preview => Strategy::Stream,
        Use::Editor | Use::Practice => Strategy::Chunks,
    };
    if strategy == Strategy::Decode && sound.decoded_bytes() > limits.decode_bytes {
        Strategy::Stream
    } else {
        strategy
    }
}

/// The chunks, by index from 0, that hold the audio from `start` to `end` seconds, with `margin` seconds more on
/// each side, clamped to the sound. `None` when the range is empty or not a number, or the chunk length is not a
/// positive number.
pub fn chunks(sound: &Sound, start: f64, end: f64, margin: f64, limits: &Limits) -> Option<RangeInclusive<u64>> {
    let length = limits.chunk_seconds;
    if !(length.is_finite() && length > 0.0 && start.is_finite() && end.is_finite() && margin.is_finite()) {
        return None;
    }
    let margin = margin.max(0.0);
    let first = (start - margin).max(0.0);
    let last = (end + margin).min(sound.seconds);
    if first > last || sound.seconds <= 0.0 || end < start {
        return None;
    }
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let index = |seconds: f64| (seconds / length).floor().min(u64::MAX as f64) as u64;
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_precision_loss
    )]
    let count = (sound.seconds / length).ceil().min(u64::MAX as f64) as u64;
    let last_index = index(last).min(count.saturating_sub(1));
    Some(index(first).min(last_index)..=last_index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn limits() -> Limits {
        Limits::default()
    }

    const SONG: Sound = Sound {
        seconds: 120.0,
        sample_rate: 48_000,
        channels: 2,
    };

    #[test]
    fn short_sounds_are_decoded_whole() {
        let short = Sound { seconds: 8.0, ..SONG };
        for use_ in [Use::Effect, Use::Play, Use::Preview, Use::Editor, Use::Practice] {
            assert_eq!(choose(use_, &short, &Limits::default()), Strategy::Decode);
        }
    }

    #[test]
    fn long_sounds_stream_or_cache_chunks_by_use() {
        let limits = Limits::default();
        assert_eq!(choose(Use::Effect, &SONG, &limits), Strategy::Decode);
        assert_eq!(choose(Use::Play, &SONG, &limits), Strategy::Stream);
        assert_eq!(choose(Use::Preview, &SONG, &limits), Strategy::Stream);
        assert_eq!(choose(Use::Editor, &SONG, &limits), Strategy::Chunks);
        assert_eq!(choose(Use::Practice, &SONG, &limits), Strategy::Chunks);
    }

    #[test]
    fn sounds_too_large_to_decode_whole_are_streamed() {
        assert_eq!(SONG.decoded_bytes(), 120 * 48_000 * 2 * 4);
        let long_effect = Sound { seconds: 600.0, ..SONG };
        assert_eq!(choose(Use::Effect, &long_effect, &Limits::default()), Strategy::Stream);
        let tight = Limits {
            decode_seconds: 200.0,
            decode_bytes: 1024,
            chunk_seconds: 2.0,
        };
        assert_eq!(choose(Use::Editor, &SONG, &tight), Strategy::Stream);
        assert_eq!(
            Sound {
                seconds: f64::NAN,
                ..SONG
            }
            .decoded_bytes(),
            0
        );
        let endless = Sound {
            seconds: f64::INFINITY,
            ..SONG
        };
        assert_eq!(endless.decoded_bytes(), u64::MAX);
        assert_eq!(choose(Use::Effect, &endless, &limits()), Strategy::Stream);
    }

    #[test]
    fn a_loop_needs_the_chunks_it_covers_and_its_margin() {
        let limits = Limits::default();
        assert_eq!(chunks(&SONG, 10.0, 15.0, 1.0, &limits), Some(4..=8));
        assert_eq!(chunks(&SONG, 0.5, 1.0, 5.0, &limits), Some(0..=3));
        assert_eq!(chunks(&SONG, 117.0, 120.0, 4.0, &limits), Some(56..=59));
        let odd = Sound { seconds: 121.0, ..SONG };
        assert_eq!(chunks(&odd, 119.0, 121.0, 0.0, &limits), Some(59..=60));
        assert_eq!(chunks(&SONG, 15.0, 10.0, 0.0, &limits), None);
        assert_eq!(chunks(&SONG, 130.0, 140.0, 0.0, &limits), None);
        assert_eq!(
            chunks(
                &SONG,
                1.0,
                2.0,
                0.0,
                &Limits {
                    chunk_seconds: 0.0,
                    ..limits
                }
            ),
            None
        );
        assert_eq!(chunks(&SONG, f64::NAN, 2.0, 0.0, &limits), None);
    }
}
