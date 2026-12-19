//! Playback control and the timeline for Universal Rhythm Game.
//!
//! This crate holds the parts of a chart player that depend on nothing but time, so that they can be tested without
//! a window, a GPU or a sound card:
//!
//! - [`Transport`] keeps the song position as playback starts, pauses, seeks, changes rate and loops between two
//!   points. It never reads a clock itself. Every call takes the host's current time, so the same calls give the same
//!   positions on any device, and a position is always worked out from the last change rather than added up frame by
//!   frame. Playing on to a time and seeking straight to the position it reaches therefore agree.
//! - [`Timeline`] converts between song seconds, beats and measures, and steps the position by seconds, beats,
//!   measures or frames.
//! - [`NoteIndex`] knows when each note of a chart starts and ends, and finds the notes that fall in a stretch of
//!   time, such as the ones on screen, and how many notes start in each part of the song.
//! - [`AutoFingers`] knows where auto play's simulated fingers are on the ring at any moment, for drawing touch
//!   trajectories, and finds the stretches that need more fingers at once than a player has to spare.
//! - [`Veil`] says how visible a note is under Hidden, Sudden, fade out and fade in, from how far along its approach
//!   it is.
//! - [`Offsets`] holds the calibration center's audio, visual, input and hit sound offsets and says which song time
//!   to hear, draw, judge an input at and start a hit sound at.
//! - [`Waveform`] sums up decoded audio so its waveform can be drawn along the timeline at any zoom.
//! - [`Bookmarks`] keeps a chart's named spots in order, for marking them on the progress bar and jumping between
//!   them.
//! - [`ResumeRules`] plans how play picks up after a pause: a countdown, a replay before the pause point and
//!   judging again from it.
//! - [`Monitor`] works out the performance monitor's frame rate, 1% low, frame times and stutters from frame
//!   timings.
//! - [`moments`] lists each note and animation start of a chart, tagged for the sound cues of `urg_audio::cues`.
//! - [`sync_check`] sums up the latency and sync self-check of the calibration center, with the clock drift over a
//!   long run.
//!
//! Positions are song seconds: the time in the audio, with beat 0 at the chart's offset. They can be negative when
//! the chart starts before the audio.
//!
//! ```
//! use urg_core::{Rational, TempoMap};
//! use urg_playback::{LoopRange, Timeline, Transport, Unit};
//!
//! let timeline = Timeline::new(TempoMap::constant(Rational::from_integer(120)).unwrap(), Rational::ZERO);
//! let mut transport = Transport::new();
//! transport.play(10.0);
//! assert_eq!(transport.position(11.5).position, 1.5);
//!
//! // Loop from beat 1 to beat 4: 0.5 s to 2 s at 120 BPM.
//! transport.set_loop(11.5, Some(LoopRange::new(0.5, 2.0).unwrap())).unwrap();
//! let later = transport.position(12.25);
//! assert_eq!((later.position, later.laps), (0.75, 1));
//!
//! // One beat forward from 0.75 s is the next beat line, at 1 s.
//! assert_eq!(timeline.step(later.position, Unit::Beats, 1), 1.0);
//! ```

pub mod benchmark;
mod bookmarks;
mod fingers;
pub mod moments;
pub mod monitor;
mod notes;
mod offsets;
mod resume;
pub mod sync_check;
mod timeline;
pub mod timing;
mod transport;
mod veil;
mod waveform;

pub use bookmarks::{Bookmark, Bookmarks, SAME_BOOKMARK};
pub use fingers::{ALTERNATE_SECONDS, AutoFingers, Crowd, Finger, Hand, HandHint, PRESS_SECONDS};
pub use monitor::Monitor;
pub use notes::{NoteIndex, NoteSpan, Place};
pub use offsets::{MAX_OFFSET, Offsets};
pub use resume::{Phase, Resume, ResumeRules};

pub use timeline::{Accent, Click, Location, MAX_CLICKS, TempoMark, Timeline, Unit};
pub use transport::{LoopRange, Playhead, RangeEnd, Transport};
pub use veil::{Cover, Veil, approach};
pub use waveform::{Peak, WAVEFORM_BLOCK, Waveform};

/// Why a playback setting was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum PlaybackError {
    /// A rate must be a finite number above zero.
    #[error("the playback rate must be a finite number above zero, not {0}")]
    InvalidRate(f64),
    /// A position or length must be a finite number.
    #[error("{0} is not a finite position")]
    NotFinite(f64),
    /// A loop must end after it starts.
    #[error("a loop must end after it starts, not run from {start} to {end}")]
    EmptyLoop {
        /// Where the loop was to start.
        start: f64,
        /// Where the loop was to end.
        end: f64,
    },
    /// A rewind or countdown must be a finite number of seconds, 0 or more.
    #[error("a rewind or countdown must be a finite number of seconds, 0 or more, not {0}")]
    InvalidWait(f64),
    /// A calibration offset must be a finite number of seconds within [`MAX_OFFSET`] either way.
    #[error("a calibration offset must be a finite number of seconds from -2 to 2, not {0}")]
    InvalidOffset(f64),
    /// Audio needs at least one channel and a sample rate that is a finite number above zero.
    #[error(
        "audio needs at least one channel and a sample rate above zero, not {channels} channels at {sample_rate} Hz"
    )]
    InvalidAudio {
        /// The number of channels given.
        channels: usize,
        /// The sample rate given.
        sample_rate: f64,
    },
}
