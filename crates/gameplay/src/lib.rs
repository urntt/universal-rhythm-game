//! Judgment and scoring for Universal Rhythm Game.
//!
//! A judge here never reads a clock or waits for a frame. Every input carries the song time at which it happened,
//! and the judge works out what happened in between from those times alone, so the same inputs give the same
//! judgments whether the host updates on every input, at a fixed rate or as fast as it can, and at any frame rate.
//!
//! The first judge is [`falling::KeyJudge`], the full-screen key mode of judgment-line charts: every new key press
//! tries to hit the earliest Tap or Hold head, and holding any key catches Drags and Flicks, as in Phira's keyboard
//! play. [`ring`] grades ring notes and scores ring charts as MajdataPlay does; its input judge is still to come.
//!
//! ```
//! use urg_gameplay::falling::{Grade, KeyJudge};
//! use urg_urc::ChartFormat;
//!
//! let bytes = br#"{"META": {"RPEVersion": 150, "offset": 0}, "BPMList": [{"bpm": 120, "startTime": [0, 0, 1]}],
//!   "judgeLineList": [{"notes": [{"type": 1, "startTime": [1, 0, 1], "endTime": [1, 0, 1], "positionX": 0,
//!   "above": 1, "isFake": 0, "speed": 1, "size": 1, "yOffset": 0, "visibleTime": 999, "alpha": 255}],
//!   "eventLayers": []}]}"#;
//! let chart = &urg_format_rpe::Rpe.import(bytes).unwrap().document.charts[0];
//! let mut judge = KeyJudge::new(chart, 1.0).unwrap();
//! // The tap is at beat 1, 0.5 s into the song; the key goes down 30 ms late.
//! judge.press(0.53).unwrap();
//! judge.release(0.6).unwrap();
//! judge.finish();
//! assert_eq!(judge.judgments()[0].grade, Grade::Perfect);
//! assert_eq!(judge.score().score(), 1_000_000);
//! ```

pub mod falling;
pub mod ring;

/// Why an input or a setting was refused.
#[derive(Debug, Clone, Copy, PartialEq, thiserror::Error)]
pub enum JudgeError {
    /// Inputs must come in time order, and not before a time the judge has already moved past.
    #[error("an input at {at} s came after the judge had reached {reached} s")]
    InputInThePast {
        /// When the input happened.
        at: f64,
        /// How far the judge had got.
        reached: f64,
    },
    /// A time must be a finite number.
    #[error("{0} is not a finite time")]
    NotFinite(f64),
    /// The playback rate must be a finite number above zero.
    #[error("the playback rate must be a finite number above zero, not {0}")]
    InvalidRate(f64),
    /// Ring keys are numbered 1 to 8.
    #[error("there is no key {0}; ring keys are numbered 1 to 8")]
    InvalidKey(u8),
}
