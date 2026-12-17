//! The calibration offsets of a device or a chart, and where each applies.

use crate::PlaybackError;

/// The largest offset either way, in seconds. A device more than this far off cannot be played in time anyway, and
/// a larger value is far more likely a typo.
pub const MAX_OFFSET: f64 = 2.0;

/// The calibration center's four offsets, in real seconds, as VISION keeps them apart: each says how much later
/// something reaches the player than the player expects it, and is positive when late. All four start at 0.
///
/// - `audio`: how long after the player plays a sound it is heard, such as the delay of Bluetooth headphones;
/// - `visual`: how long after a frame is drawn it is seen;
/// - `input`: how long after a key is pressed the press reaches the game;
/// - `hitsound`: how long after a hit sound is started it is heard, beyond `audio`.
///
/// The song plays on the audio clock, so the song time the player hears runs `audio` behind the playhead, and
/// frames and inputs are placed against what is heard. Offsets are real seconds and become song seconds at the
/// playback rate. A device's offsets and a chart's own adjustment add up with [`Offsets::plus`], so changing one
/// chart leaves other songs and devices alone.
///
/// ```
/// use urg_playback::Offsets;
///
/// let headphones = Offsets { audio: 0.2, hitsound: 0.03, ..Offsets::default() }.check().unwrap();
/// // At playhead 10 s the player hears 9.8 s: draw that, and an input that arrives now was pressed at 9.8 s.
/// assert!((headphones.heard(10.0, 1.0) - 9.8).abs() < 1e-12);
/// assert!((headphones.draw_at(10.0, 1.0) - 9.8).abs() < 1e-12);
/// assert!((headphones.input_at(10.0, 1.0) - 9.8).abs() < 1e-12);
/// // A hit sound for the note at 12 s starts at playhead 11.97 s to be heard with the music's 12 s.
/// assert!((headphones.hitsound_at(12.0, 1.0) - 11.97).abs() < 1e-12);
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Offsets {
    /// How late sound is heard.
    pub audio: f64,
    /// How late frames are seen.
    pub visual: f64,
    /// How late inputs arrive.
    pub input: f64,
    /// How late hit sounds are heard, beyond `audio`.
    pub hitsound: f64,
}

impl Offsets {
    /// No offsets.
    pub const ZERO: Self = Self {
        audio: 0.0,
        visual: 0.0,
        input: 0.0,
        hitsound: 0.0,
    };

    /// The offsets, if every one is a finite number of seconds no further than [`MAX_OFFSET`] either way.
    ///
    /// # Errors
    ///
    /// Returns [`PlaybackError::InvalidOffset`] with the first offset that is not.
    pub fn check(self) -> Result<Self, PlaybackError> {
        for offset in [self.audio, self.visual, self.input, self.hitsound] {
            if !offset.is_finite() || offset.abs() > MAX_OFFSET {
                return Err(PlaybackError::InvalidOffset(offset));
            }
        }
        Ok(self)
    }

    /// Both sets of offsets together, such as a device's and a chart's own adjustment.
    #[must_use]
    pub fn plus(self, other: Self) -> Self {
        Self {
            audio: self.audio + other.audio,
            visual: self.visual + other.visual,
            input: self.input + other.input,
            hitsound: self.hitsound + other.hitsound,
        }
    }

    /// The song time the player hears when the playhead is at `position`, playing at `rate`.
    #[must_use]
    pub fn heard(&self, position: f64, rate: f64) -> f64 {
        position - self.audio * rate
    }

    /// The song time to draw a frame for at playhead `position`: what will be heard when the frame is seen,
    /// `visual` later.
    #[must_use]
    pub fn draw_at(&self, position: f64, rate: f64) -> f64 {
        self.heard(position, rate) + self.visual * rate
    }

    /// The song time of an input that reached the game at playhead `position`: what was heard when it was pressed,
    /// `input` earlier. Give this time to a judge.
    #[must_use]
    pub fn input_at(&self, position: f64, rate: f64) -> f64 {
        self.heard(position, rate) - self.input * rate
    }

    /// The playhead position at which to start a hit sound so that it is heard with song time `at`. Hit sounds go
    /// out with the music, so only `hitsound` moves them.
    #[must_use]
    pub fn hitsound_at(&self, at: f64, rate: f64) -> f64 {
        at - self.hitsound * rate
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-12
    }

    #[test]
    fn offsets_turn_into_song_seconds_at_the_rate() {
        let offsets = Offsets {
            audio: 0.1,
            visual: 0.05,
            input: 0.02,
            hitsound: 0.01,
        };
        assert!(close(offsets.heard(10.0, 2.0), 9.8));
        assert!(close(offsets.draw_at(10.0, 2.0), 9.9));
        assert!(close(offsets.input_at(10.0, 2.0), 9.76));
        assert!(close(offsets.hitsound_at(5.0, 0.5), 4.995));
        assert_eq!(Offsets::ZERO.input_at(3.0, 1.5), 3.0);
        assert_eq!(Offsets::default(), Offsets::ZERO);
    }

    #[test]
    fn a_chart_adjustment_adds_to_the_device() {
        let device = Offsets {
            audio: 0.2,
            ..Offsets::ZERO
        };
        let chart = Offsets {
            audio: -0.05,
            input: 0.01,
            ..Offsets::ZERO
        };
        let both = device.plus(chart);
        assert!(close(both.audio, 0.15));
        assert!(close(both.input, 0.01));
        assert_eq!(device.plus(Offsets::ZERO), device);
    }

    #[test]
    fn offsets_must_be_finite_and_near() {
        assert!(
            Offsets {
                visual: -MAX_OFFSET,
                ..Offsets::ZERO
            }
            .check()
            .is_ok()
        );
        for bad in [f64::NAN, f64::INFINITY, 2.5, -3.0] {
            let offsets = Offsets {
                hitsound: bad,
                ..Offsets::ZERO
            };
            assert!(matches!(offsets.check(), Err(PlaybackError::InvalidOffset(_))), "{bad}");
        }
    }
}
