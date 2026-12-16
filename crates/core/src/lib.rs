//! Shared building blocks for Universal Rhythm Game components.
//!
//! - [`Rational`] stores chart time values exactly, so that triplets and decimal BPM values never drift.
//! - [`TempoMap`] converts between beat positions and seconds.
//! - [`Span`] is a length of time that remembers whether it follows the tempo map or stays fixed in seconds.
//! - [`Diagnostic`] reports problems with a stable code and a location.
//!
//! The crate has no dependency on graphics, audio or the file system, so command-line tools and servers can use it
//! without initializing a window or a sound device.

pub mod diagnostics;
pub mod rational;
pub mod tempo;
pub mod time;

pub use diagnostics::{Diagnostic, Location, Severity, TextPosition};
pub use rational::{Rational, RationalError};
pub use tempo::{TempoChange, TempoError, TempoMap};
pub use time::Span;
