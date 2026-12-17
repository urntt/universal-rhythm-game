//! Shared interface pieces for Universal Rhythm Game, as VISION's text layout and font rendering describes them.
//!
//! - [`markup`] reads the small rich text markup of titles, comments and descriptions into styled pieces: bold,
//!   italic, underline, color, relative size and inline icons, with a plain text for search and screen readers.
//! - [`lyrics`] reads LRC lyrics, word-timed lines included, and says which line and how many of its characters are
//!   lit at a moment of the song, for karaoke-style lyrics.
//!
//! Laying text out and drawing it are the renderer's; this crate decides what to draw, so that every platform shows
//! the same text.

pub mod lyrics;
pub mod markup;
