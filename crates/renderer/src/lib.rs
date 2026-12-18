//! Rendering for Universal Rhythm Game, as VISION's graphics rendering describes it (D293).
//!
//! - [`lines`] works out where each judgment line and each of its notes is drawn at a moment of the song, and how
//!   opaque it is, as Phira draws judgment-line charts.
//! - [`ring`] works out where each ring note, slide path and slide star is drawn at a moment, how large and how
//!   opaque it is, as MajdataPlay draws ring charts (D297).
//! - [`svg`] draws a frame as a plain SVG picture, without a skin (D319).
//!
//! What is drawn at a moment is worked out from that moment alone, so a frame after playing on and the same frame
//! after seeking there are the same, and rendering tests can compare frames without a graphics device. A graphics
//! backend draws the frames with the skin's textures.

pub mod lines;
pub mod ring;
pub mod svg;

use urg_playback::Veil;

/// The visual mods a scene draws with (D312), as VISION's visual changes describe them. The host builds it from the
/// run's mods; only the drawing changes, never what is judged.
#[derive(Debug, Clone, PartialEq)]
pub struct Visuals {
    /// The veils that hide part of each note's approach, such as Hidden and Sudden. With more than one, a note's
    /// opacity is the product of theirs.
    pub veils: Vec<Veil>,
    /// How large notes are drawn against their usual size.
    pub note_size: f64,
    /// Whether slide tracks are left out; their stars are still drawn.
    pub hides_slide_tracks: bool,
    /// Whether judgment lines are left out; their notes are still drawn.
    pub hides_lines: bool,
}

impl Default for Visuals {
    fn default() -> Self {
        Self {
            veils: Vec::new(),
            note_size: 1.0,
            hides_slide_tracks: false,
            hides_lines: false,
        }
    }
}

impl Visuals {
    /// How opaque the veils leave a note at `approach`, as [`urg_playback::approach`] gives it.
    #[must_use]
    pub fn opacity(&self, approach: f64) -> f64 {
        self.veils.iter().map(|veil| veil.opacity(approach)).product()
    }

    /// The size to draw a note at whose size is `scale` without the mods. A size that is not a finite number
    /// above zero leaves notes as they are.
    #[must_use]
    pub fn size(&self, scale: f64) -> f64 {
        if self.note_size.is_finite() && self.note_size > 0.0 {
            scale * self.note_size
        } else {
            scale
        }
    }
}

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
