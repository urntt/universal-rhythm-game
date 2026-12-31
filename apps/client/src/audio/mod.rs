//! Desktop preview audio. Decoders and the mixer run away from the device's real-time callback.

mod device;
mod formats;
mod mixer;
mod routes;
mod track;

#[cfg(test)]
#[path = "../../../../tests/support/wav.rs"]
mod wav;

pub use device::{FRAMES as MIX_BLOCK_FRAMES, Output, OutputInterrupted, OutputRoute, UnderrunCounts};
pub use formats::{OutputFormats, StreamFormat, low_latency_buffer};
pub use mixer::{Clip, Controls, MAX_CLIP_SECONDS, Mixer, Plan};
pub use routes::{Endpoint, OutputKey, available_outputs, resolve_output_key};
pub use track::{LoadStatus, Loading, Recording, Track, Window};

/// Highest source and device sample rate accepted by the desktop mixer, in Hz.
pub const MAX_SAMPLE_RATE: u32 = 384_000;
