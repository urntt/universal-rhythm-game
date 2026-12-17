//! Audio policy for Universal Rhythm Game, as VISION's audio loading strategies, speed and pitch, and advanced audio
//! settings describe them.
//!
//! - [`devices`] picks the output device to play on and the settings saved for it, calibration included.
//! - [`loading`] picks whether a sound is decoded whole, streamed or decoded in cached chunks, and which chunks a
//!   practice loop or the editor's view needs.
//! - [`speed`] turns the playback rate and the pitch setting into what the audio engine has to do: change tempo
//!   alone, resample, or both.
//!
//! The host decodes and plays the sound; this crate decides how, so that every platform behaves the same way.

pub mod devices;
pub mod loading;
pub mod speed;
