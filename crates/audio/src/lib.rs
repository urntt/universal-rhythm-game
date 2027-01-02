//! Audio policy for Universal Rhythm Game, as VISION's audio loading strategies, speed and pitch, and advanced audio
//! settings describe them.
//!
//! - [`analysis`] turns decoded samples into a waveform to draw at any zoom, and into the loudness, frequency bands
//!   and onsets that effects can follow.
//! - [`cues`] plays sounds every so many beats, at given beats, or on each note or other moment of the chart.
//! - [`devices`] picks the output device to play on and the settings saved for it, calibration included.
//! - [`effects`] runs filters, echo and reverb over a stream the same way on every platform.
//! - [`keysound`] decides when a note's key sound or assist sound starts and stops, from the hit or the chart time,
//!   and how a slide's progress changes pitch, volume or pan.
//! - [`loudness`] measures integrated music loudness and sample peaks for matched playback levels.
//! - [`mix`] arranges clips on tracks for the editor's multitrack mix and says which play at a moment, how loud and
//!   where.
//! - [`loading`] picks whether a sound is decoded whole, streamed or decoded in cached chunks, and which chunks a
//!   practice loop or the editor's view needs.
//! - [`speed`] turns the playback rate and the pitch setting into what the audio engine has to do: change tempo
//!   alone, resample, or both.
//! - [`stretch`] reads stereo frames at that speed, aligning overlapping grains to keep the pitch.
//!
//! The host decodes and plays the sound; this crate decides how, so that every platform behaves the same way.

pub mod analysis;
pub mod cues;
pub mod devices;
pub mod effects;
pub mod keysound;
pub mod loading;
pub mod loudness;
pub mod mix;
pub mod speed;
pub mod stretch;
