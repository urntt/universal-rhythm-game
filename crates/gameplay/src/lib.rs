//! Judgment and scoring for Universal Rhythm Game.
//!
//! A judge here never reads a clock or waits for a frame. Every input carries the song time at which it happened,
//! and the judge works out what happened in between from those times alone, so the same inputs give the same
//! judgments whether the host updates on every input, at a fixed rate or as fast as it can, and at any frame rate.
//!
//! There are three judges:
//!
//! - [`falling::KeyJudge`] is the full-screen key mode of judgment-line charts: every new key press tries to hit the
//!   earliest Tap or Hold head, and holding any key catches Drags and Flicks, as in Phira's keyboard play. With
//!   zones, the screen is split into strips that each play this way with keys of their own.
//! - [`falling::TouchJudge`] plays judgment-line charts by touch, as Phira's touch play does: a new touch picks the
//!   nearest note in time and along its line, and touches held near Drags and Holds catch and hold them.
//! - [`ring::KeyJudge`] plays ring charts with eight keys, one for each position on the ring, as MajdataPlay's
//!   button play does, or with keys not told apart in the full-screen key mode ([`ring::ButtonScheme`]), with
//!   Touches and slide paths played as the player picks ([`ring::Schemes`]) and the modern or classic rules
//!   ([`ring::JudgeMode`]). [`ring`] also grades ring notes and scores ring charts.
//!
//! Both say when they next have something to settle with no new input (`next_event`), and [`updates`] turns that and
//! the player's update mode into when the host updates next.
//!
//! Both take the keys held when play picks up after a pause (`hold_keys`), so a pause can rewind and replay the song
//! without scoring anything twice.
//!
//! [`calibration`] suggests an input offset from taps along with a beat or from the press offsets of earlier runs.
//!
//! [`demo`] looks up the perfect auto-play hits, combo and score at any song position without replaying input.
//!
//! [`compound`] makes one result from the stages of a compound note by any of VISION's six methods (D205).
//!
//! [`cross`] scores a play of a ring chart converted to judgment lines as the source chart, by note or with each
//! slide path's Drags sharing its score.
//!
//! [`challenge`] fails a run on a Miss, a broken combo, a grade below a chosen tier, too many misses or an empty
//! life bar, with the judgments of either judge.
//!
//! [`history`] keeps a chart's runs in order of play and works out the personal best from those that count.
//! [`results`] decides whether the results screen saves a run's score, input replay and video recording or asks.
//! [`migrate`] reads score backups from other players, for now MajdataPlay's, as runs for the history, and
//! [`progress`] sums a chart's history up for its details page.
//! [`retention`] lists the saved replays and recordings to clean up under the player's policy.
//!
//! [`mods`] describes a combination of mods for a preset or a run's history, finds the ones that clash and tells
//! which keep a run out of the personal best.
//!
//! [`practice`] finds the latest mistake of a run and the stretches where mistakes crowd together, to practice them.
//!
//! [`presets`] keeps a player's judgment preset: the rules of each playstyle under one name, saved and shared as JSON.
//!
//! [`reactions`] turns a run's hits and misses, and the music's loudness, into what animations that react to play
//! read (D223).
//!
//! [`replay`] records the inputs of a run and plays them into a judge again, to replay the run or judge it under
//! other rules, and [`simulate`] lists the grades such a simulation changes.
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
//!
//! A ring chart, read from Simai:
//!
//! ```
//! use urg_gameplay::ring::{ButtonScheme, Grade, KeyJudge, Schemes, SlideScheme, TouchScheme};
//! use urg_urc::ChartFormat;
//!
//! // At 120 BPM in quarter notes: a Tap of key 1 at 0 s and a slide from key 3 to key 7 at 1 s, whose star waits a
//! // beat and moves from 1.5 s to 2 s.
//! let bytes = b"&first=0\n&inote_5=(120){4}1,,3-7[4:1],E\n";
//! let chart = &urg_format_simai::Simai.import(bytes).unwrap().document.charts[0];
//! let schemes = Schemes { buttons: ButtonScheme::Keys, touch: TouchScheme::AnyKey, slide: SlideScheme::HoldAnyKey };
//! let mut judge = KeyJudge::new(chart, 1.0, schemes).unwrap();
//! judge.press(1, 0.0).unwrap();
//! judge.release(1, 0.1).unwrap();
//! // Key 3 hits the slide head and stays down while the star moves.
//! judge.press(3, 1.0).unwrap();
//! judge.release(3, 2.1).unwrap();
//! judge.finish();
//! assert_eq!(judge.part_count(), 3);
//! assert!(judge.judgments().iter().all(|judgment| judgment.grade == Grade::CriticalPerfect));
//! // Without Breaks there is no bonus, so the highest achievement is 100%.
//! assert_eq!(judge.score().achievement(), 100.0);
//! ```

pub mod calibration;
pub mod challenge;
pub mod compound;
pub mod cross;
pub mod demo;
pub mod falling;
pub mod history;
pub mod migrate;
pub mod mods;
pub mod practice;
pub mod presets;
pub mod progress;
pub mod reactions;
pub mod replay;
pub mod results;
pub mod retention;
pub mod ring;
pub mod simulate;
pub mod updates;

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
    /// A list of automatic touch inputs would exceed the replay budget.
    #[error("auto play needs more than {limit} touch events; increase the rate or shorten the chart")]
    AutoTouchLimit {
        /// Maximum number of events in the complete replay.
        limit: usize,
    },
    /// Sustained motion during Holds would require too many real-time checks to replay.
    #[error("moving Holds need more than {limit} checks; increase the rate or shorten the motion")]
    HoldCheckLimit {
        /// Maximum estimated checks over the moving parts of all Holds.
        limit: usize,
    },
    /// The rate is too low for the grid to advance at the precision of song time.
    #[error("touch sampling cannot advance at this playback rate; increase the rate")]
    TouchResolution,
    /// The falling judge's limits are finite, not below zero, and each window is inside the next.
    #[error("the judgment windows must be finite, not below zero, and each inside the next")]
    InvalidLimits,
    /// Judgment windows are scaled by a finite number above zero.
    #[error("windows must be scaled by a finite number above zero, not {0}")]
    InvalidWindows(f64),
    /// Ring keys are numbered 1 to 8.
    #[error("there is no key {0}; ring keys are numbered 1 to 8")]
    InvalidKey(u8),
    /// A screen is split into 1 to [`falling::MAX_ZONES`] zones.
    #[error("a screen cannot be split into {0} zones; use 1 to 16")]
    InvalidZones(u8),
    /// Zones are numbered from 0 to one less than their count.
    #[error("there is no zone {zone}; the screen has {zones} zones, numbered from 0")]
    InvalidZone {
        /// The zone that was given.
        zone: usize,
        /// How many zones there are.
        zones: usize,
    },
}
