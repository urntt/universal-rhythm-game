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
//!
//! # Examples
//!
//! Where the notes of a Simai chart are 0.4 seconds in, and the same moment as a picture:
//!
//! ```
//! use urg_renderer::ring::{RingPart, RingScene, RingSettings};
//! use urg_urc::ChartFormat;
//!
//! let document = urg_format_simai::Simai.import(b"&inote_5=(120){4}1,2,E\n")?.document;
//! let scene = RingScene::new(&document.charts[0], RingSettings::default()).expect("the chart has ring notes");
//! let frame = scene.auto_frame(0.4);
//! let tap = frame
//!     .notes
//!     .iter()
//!     .find(|note| matches!(note.part, RingPart::Tap { .. }))
//!     .expect("the Tap on key 2 is on its way");
//! assert!(tap.x > 0.0 && tap.y > 0.0, "key 2 is up and to the right");
//! let picture = urg_renderer::svg::ring_svg(&scene, &frame, 540.0);
//! assert!(picture.starts_with("<svg "));
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```
//!
//! A judgment line is drawn where its animation puts it, and played notes leave hit effects:
//!
//! ```
//! use urg_renderer::lines::LineScene;
//! use urg_urc::ChartFormat;
//!
//! let json = r#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
//!     "judgeLineList": [{"notes": [{"type": 1, "startTime": [2, 0, 1], "endTime": [2, 0, 1], "positionX": 0,
//!         "above": 1, "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255}],
//!     "eventLayers": [{"moveYEvents": [{"start": -300, "end": -300, "startTime": [0, 0, 1],
//!         "endTime": [0, 0, 1]}]}]}]}"#;
//! let chart = urg_format_rpe::Rpe.import(json.as_bytes())?.document.charts.remove(0);
//! let scene = LineScene::new(&chart).expect("the chart has judgment lines");
//! let frame = scene.auto_frame(0.5);
//! assert_eq!(frame.lines[0].pose.y, -300.0);
//! assert!(scene.auto_effects(0.5, 1.0).is_empty(), "nothing is hit before the note's time");
//! assert_eq!(scene.auto_effects(1.2, 1.0).len(), 1, "the Tap was hit at one second");
//! # Ok::<(), Box<dyn std::error::Error>>(())
//! ```

pub mod batch;
pub mod line_texture;
pub mod lines;
pub mod ring;
pub mod svg;

/// How a local preview draws notes. Does not affect song time, hit effects or judgment.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Preview {
    /// Hit notes at their scheduled times. Otherwise show them without simulated input.
    pub is_auto: bool,
    /// Positive approach multiplier. Invalid values fall back to normal speed.
    pub scroll_rate: f64,
    /// For a ring, the tap speed as MajdataPlay's setting, in place of the scroll rate for Taps, Holds and slides
    /// (D813). Invalid values fall back to the scroll rate.
    pub tap_speed: Option<f64>,
    /// For a ring, the touch speed as MajdataPlay's setting, in place of the scroll rate for Touches (D813).
    pub touch_speed: Option<f64>,
}

impl Default for Preview {
    fn default() -> Self {
        Self {
            is_auto: true,
            scroll_rate: 1.0,
            tap_speed: None,
            touch_speed: None,
        }
    }
}

impl Preview {
    fn speed(self) -> f64 {
        if self.scroll_rate.is_finite() && self.scroll_rate > 0.0 {
            self.scroll_rate
        } else {
            1.0
        }
    }
}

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
