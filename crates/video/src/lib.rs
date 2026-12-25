//! Video playback policy for Universal Rhythm Game, as VISION's video playback describes it.
//!
//! - [`sync`] keeps a background video on the audio clock: which point of the video belongs to a song time, and
//!   whether the frame the decoder has is shown, held back, dropped or replaced by a seek.
//!
//! - [`grid`] aligns a fixed-rate output stream with the timeline across seeks and loop boundaries.
//!
//! The host decodes the video with the platform's backend and draws its frames; this crate decides which frame,
//! so that every backend stays in step with the chart the same way.

pub mod grid;
pub mod sync;
