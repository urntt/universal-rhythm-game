//! Rendering for Universal Rhythm Game, as VISION's graphics rendering describes it (D293).
//!
//! - [`lines`] works out where each judgment line and each of its notes is drawn at a moment of the song, and how
//!   opaque it is, as Phira draws judgment-line charts.
//! - [`ring`] works out where each ring note, slide path and slide star is drawn at a moment, how large and how
//!   opaque it is, as MajdataPlay draws ring charts (D297).
//!
//! What is drawn at a moment is worked out from that moment alone, so a frame after playing on and the same frame
//! after seeking there are the same, and rendering tests can compare frames without a graphics device. A graphics
//! backend draws the frames with the skin's textures.

pub mod lines;
pub mod ring;

/// What has happened to a note in play, for [`lines::LineScene::frame`] and [`ring::RingScene::frame`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Played {
    /// Not played yet.
    #[default]
    Waiting,
    /// A Hold being held.
    Holding,
    /// Hit, or for a Hold judged when it ended.
    Hit,
    /// Missed.
    Missed,
}
