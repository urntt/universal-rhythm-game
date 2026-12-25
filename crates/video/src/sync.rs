//! Keeping a video on the audio clock, as VISION's video playback describes it.
//!
//! The song's audio is the clock. A [`Clip`] says at which song time its first frame shows, so a background video
//! fixed at 12.345 s of the song starts there whatever the playback rate. [`Clip::frame_at`] gives the point of the
//! video that belongs to a song time, and [`action`] compares it with the frame the decoder has ready: show it, keep
//! the frame on screen while the next one is early, drop a frame that is already late, or seek when the two are so
//! far apart, as after the player drags the playhead, that decoding forward would take too long.
//!
//! ```
//! use urg_video::sync::{Action, Clip, Frame, Thresholds, action};
//!
//! let clip = Clip { start: 12.5, duration: 60.0, loops: false };
//! assert_eq!(clip.frame_at(10.0), Frame::Before);
//! assert_eq!(clip.frame_at(22.5), Frame::At(10.0));
//! let thirtieth = 1.0 / 30.0;
//! assert_eq!(action(10.0, 10.0, thirtieth, &Thresholds::default()), Action::Show);
//! assert_eq!(action(9.9, 10.0, thirtieth, &Thresholds::default()), Action::Drop);
//! assert_eq!(action(4.0, 10.0, thirtieth, &Thresholds::default()), Action::Seek(10.0));
//! ```

use serde::{Deserialize, Serialize};

/// A video placed on the song's timeline.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Clip {
    /// The song time, in seconds, at which the video's first frame shows. May be negative for a video that starts
    /// before the song.
    pub start: f64,
    /// The video's length in seconds.
    pub duration: f64,
    /// Whether it starts again from the beginning when it ends.
    #[serde(default)]
    pub loops: bool,
}

/// What the video shows at a song time.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "frame", content = "at")]
pub enum Frame {
    /// The video has not started: show the static background, or nothing.
    Before,
    /// The video at this many seconds from its start.
    At(f64),
    /// The video has ended and does not loop: keep its last frame.
    After,
}

impl Clip {
    /// The point of the video for `song_time`. A video with no length, or with a length or start that is not a
    /// number, never shows.
    pub fn frame_at(&self, song_time: f64) -> Frame {
        if !(self.duration.is_finite() && self.duration > 0.0 && self.start.is_finite() && song_time.is_finite()) {
            return Frame::Before;
        }
        let elapsed = song_time - self.start;
        if !elapsed.is_finite() || elapsed < 0.0 {
            Frame::Before
        } else if elapsed < self.duration {
            Frame::At(elapsed)
        } else if self.loops {
            Frame::At(elapsed.rem_euclid(self.duration))
        } else {
            Frame::After
        }
    }
}

/// Where the actions change, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Thresholds {
    /// Seek instead of decoding forward or waiting when the frame is this far from where it should be.
    pub seek_after: f64,
}

impl Default for Thresholds {
    /// Half a second.
    fn default() -> Self {
        Self { seek_after: 0.5 }
    }
}

/// What to do with the frame the decoder has ready.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "action", content = "to")]
pub enum Action {
    /// Show it now.
    Show,
    /// It is early: keep the frame on screen and ask again next time.
    Wait,
    /// It is late by more than a frame: throw it away and take the next one.
    Drop,
    /// It is too far off: seek the decoder to this point of the video.
    Seek(f64),
}

/// What to do with the decoded frame stamped `frame` when the video should be at `target`, both in seconds of
/// video, for a video whose frames last `frame_duration` seconds.
///
/// A frame within half a frame before the target, or less than a whole frame after it, is shown, so that a frame is
/// on screen for about its own length. A frame further ahead waits, one further behind is dropped, and anything
/// more than [`Thresholds::seek_after`] away seeks. A frame duration that is not a positive number counts as 1/30 s.
pub fn action(frame: f64, target: f64, frame_duration: f64, thresholds: &Thresholds) -> Action {
    let frame_duration = if frame_duration.is_finite() && frame_duration > 0.0 {
        frame_duration
    } else {
        1.0 / 30.0
    };
    let late = target - frame;
    if !late.is_finite() || late.abs() > thresholds.seek_after.max(frame_duration) {
        Action::Seek(target)
    } else if late < -frame_duration / 2.0 {
        Action::Wait
    } else if late >= frame_duration {
        Action::Drop
    } else {
        Action::Show
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 30.0;

    #[test]
    fn a_loop_cannot_return_a_non_finite_time_after_subtraction_overflow() {
        let clip = Clip {
            start: -f64::MAX,
            duration: 2.0,
            loops: true,
        };
        assert_eq!(clip.frame_at(f64::MAX), Frame::Before);
    }

    #[test]
    fn the_video_starts_at_its_song_time() {
        let clip = Clip {
            start: 2.0,
            duration: 5.0,
            loops: false,
        };
        assert_eq!(clip.frame_at(1.999), Frame::Before);
        assert_eq!(clip.frame_at(2.0), Frame::At(0.0));
        assert_eq!(clip.frame_at(6.5), Frame::At(4.5));
        assert_eq!(clip.frame_at(7.0), Frame::After);
        let early = Clip { start: -1.0, ..clip };
        assert_eq!(early.frame_at(0.0), Frame::At(1.0));
    }

    #[test]
    fn a_looping_video_starts_again() {
        let clip = Clip {
            start: 2.0,
            duration: 5.0,
            loops: true,
        };
        assert_eq!(clip.frame_at(7.0), Frame::At(0.0));
        assert_eq!(clip.frame_at(13.5), Frame::At(1.5));
        assert_eq!(clip.frame_at(1.0), Frame::Before);
    }

    #[test]
    fn broken_clips_never_show() {
        assert_eq!(
            Clip {
                start: 0.0,
                duration: 0.0,
                loops: true
            }
            .frame_at(1.0),
            Frame::Before
        );
        assert_eq!(
            Clip {
                start: f64::NAN,
                duration: 5.0,
                loops: false
            }
            .frame_at(1.0),
            Frame::Before
        );
        assert_eq!(
            Clip {
                start: 0.0,
                duration: 5.0,
                loops: false
            }
            .frame_at(f64::INFINITY),
            Frame::Before
        );
    }

    #[test]
    fn frames_near_the_target_show_and_others_wait_or_drop() {
        let thresholds = Thresholds::default();
        assert_eq!(action(10.0, 10.0, FRAME, &thresholds), Action::Show);
        assert_eq!(action(10.0, 10.0 + FRAME * 0.9, FRAME, &thresholds), Action::Show);
        assert_eq!(action(10.0, 10.0 - FRAME * 0.4, FRAME, &thresholds), Action::Show);
        assert_eq!(action(10.0, 10.0 - FRAME * 0.6, FRAME, &thresholds), Action::Wait);
        assert_eq!(action(10.0, 10.0 + FRAME * 1.01, FRAME, &thresholds), Action::Drop);
    }

    #[test]
    fn frames_far_off_seek() {
        let thresholds = Thresholds::default();
        assert_eq!(action(10.0, 10.6, FRAME, &thresholds), Action::Seek(10.6));
        assert_eq!(action(10.0, 9.4, FRAME, &thresholds), Action::Seek(9.4));
        assert_eq!(action(f64::NAN, 3.0, FRAME, &thresholds), Action::Seek(3.0));
        // A slide show at one frame a second waits rather than seeking for every frame.
        assert_eq!(action(10.0, 9.0, 1.0, &thresholds), Action::Wait);
        assert_eq!(action(10.0, 10.0, 0.0, &thresholds), Action::Show);
    }

    #[test]
    fn actions_and_frames_read_as_json() {
        assert_eq!(
            serde_json::to_string(&Action::Seek(1.5)).unwrap_or_default(),
            r#"{"action":"seek","to":1.5}"#
        );
        assert_eq!(
            serde_json::to_string(&Frame::At(2.0)).unwrap_or_default(),
            r#"{"frame":"at","at":2.0}"#
        );
        assert_eq!(
            serde_json::to_string(&Frame::After).unwrap_or_default(),
            r#"{"frame":"after"}"#
        );
        let clip: Clip = serde_json::from_str(r#"{"start": 1, "duration": 2}"#).unwrap_or(Clip {
            start: 0.0,
            duration: 0.0,
            loops: true,
        });
        assert!(!clip.loops);
    }
}
