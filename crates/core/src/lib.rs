//! Shared building blocks for Universal Rhythm Game components.
//!
//! - [`Rational`] stores chart time values exactly, so that triplets and decimal BPM values never drift.
//! - [`TempoMap`] converts between beat positions and seconds.
//! - [`Span`] is a length of time that remembers whether it follows the tempo map or stays fixed in seconds.
//! - [`Diagnostic`] reports problems with a stable code and a location.
//!
//! The crate has no dependency on graphics, audio or the file system, so command-line tools and servers can use it
//! without initializing a window or a sound device.
//!
//! # Examples
//!
//! Beat positions stay exact through tempo changes:
//!
//! ```
//! use urg_core::{Rational, TempoChange, TempoMap};
//!
//! let tempo = TempoMap::new(vec![
//!     TempoChange { beat: Rational::ZERO, bpm: "120".parse()? },
//!     TempoChange { beat: Rational::from_integer(4), bpm: "150".parse()? },
//! ])?;
//! // Four beats at 120 BPM take 2 seconds; one more at 150 BPM takes 0.4.
//! assert_eq!(tempo.seconds_at(Rational::from_integer(5))?, "2.4".parse()?);
//! // A triplet stays a third of a beat instead of 0.333….
//! assert_eq!(Rational::new(1, 3)?.to_string(), "1/3");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod diagnostics;
pub mod rational;
pub mod tempo;
pub mod time;

pub use diagnostics::{Diagnostic, Location, Severity, TextPosition};
pub use rational::{Rational, RationalError};
pub use tempo::{TempoChange, TempoError, TempoMap};
pub use time::Span;
