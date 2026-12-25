//! Desktop preview audio. Decoders and the mixer run away from the device's real-time callback.

mod device;
mod mixer;
mod routes;
mod track;

pub use device::{Output, OutputInterrupted};
pub use mixer::{Controls, Mixer, Plan};
pub use routes::{Endpoint, OutputKey, available_outputs};
pub use track::{Track, Window};
