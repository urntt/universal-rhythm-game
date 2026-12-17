//! How playback speed and pitch combine, as VISION's speed and pitch describe them.
//!
//! By default a slower or faster song keeps its pitch: at 0.75× the music slows down and sounds the same. The
//! player may instead let the pitch follow the speed, like a record played slower, or set the pitch on its own.
//! [`Speed::processing`] gives what the audio engine has to do. Resampling alone changes speed and pitch together
//! and is cheap; any other combination needs time stretching.
//!
//! ```
//! use urg_audio::speed::{Pitch, Speed};
//!
//! let slow = Speed { rate: 0.75, pitch: Pitch::Keep };
//! let processing = slow.processing().expect("0.75 is a valid rate");
//! assert_eq!(processing.pitch_ratio, 1.0);
//! assert!(processing.needs_stretching);
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// The slowest rate.
pub const MIN_RATE: f64 = 0.25;
/// The fastest rate.
pub const MAX_RATE: f64 = 4.0;
/// The furthest the pitch may move on its own, in semitones either way.
pub const MAX_SEMITONES: f64 = 12.0;

/// What happens to the pitch when the speed changes.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "mode", content = "semitones")]
pub enum Pitch {
    /// The pitch stays the same.
    #[default]
    Keep,
    /// The pitch rises and falls with the speed.
    FollowSpeed,
    /// The pitch is moved by this many semitones, whatever the speed.
    Shift(f64),
}

/// A playback speed with its pitch setting.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Speed {
    /// The playback rate: 1 is normal speed.
    pub rate: f64,
    /// What happens to the pitch.
    #[serde(default)]
    pub pitch: Pitch,
}

impl Default for Speed {
    fn default() -> Self {
        Self {
            rate: 1.0,
            pitch: Pitch::Keep,
        }
    }
}

/// Why a speed cannot be used.
#[derive(Debug, Clone, Copy, PartialEq, Error, Serialize)]
#[serde(rename_all = "snake_case", tag = "problem", content = "value")]
pub enum Invalid {
    /// The rate is not a number from [`MIN_RATE`] to [`MAX_RATE`].
    #[error("the rate {0} is not from {MIN_RATE} to {MAX_RATE}")]
    Rate(f64),
    /// The pitch shift is not a number within [`MAX_SEMITONES`] either way.
    #[error("the pitch shift {0} is not within {MAX_SEMITONES} semitones")]
    Semitones(f64),
}

/// What the audio engine has to do.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Processing {
    /// How fast the music moves: 1 is normal speed.
    pub tempo: f64,
    /// How much higher the pitch sounds: 1 is unchanged and 2 is an octave up.
    pub pitch_ratio: f64,
    /// Whether tempo and pitch differ, so that resampling alone cannot give both and the engine has to stretch
    /// time.
    pub needs_stretching: bool,
}

/// Differences smaller than this count as equal, so that a rounded rate does not switch stretching on.
const EPSILON: f64 = 1e-9;

impl Speed {
    /// What the audio engine has to do for this speed.
    ///
    /// # Errors
    ///
    /// [`Invalid::Rate`] for a rate outside [`MIN_RATE`] to [`MAX_RATE`] and [`Invalid::Semitones`] for a shift
    /// beyond [`MAX_SEMITONES`], or either not a number.
    pub fn processing(&self) -> Result<Processing, Invalid> {
        if !(MIN_RATE..=MAX_RATE).contains(&self.rate) {
            return Err(Invalid::Rate(self.rate));
        }
        let pitch_ratio = match self.pitch {
            Pitch::Keep => 1.0,
            Pitch::FollowSpeed => self.rate,
            Pitch::Shift(semitones) => {
                if !(-MAX_SEMITONES..=MAX_SEMITONES).contains(&semitones) {
                    return Err(Invalid::Semitones(semitones));
                }
                (semitones / 12.0).exp2()
            }
        };
        Ok(Processing {
            tempo: self.rate,
            pitch_ratio,
            needs_stretching: (self.rate - pitch_ratio).abs() > EPSILON,
        })
    }

    /// A name for the audio rendered ahead for this speed, so that the cache keeps one copy per speed and pitch;
    /// `None` for a speed that needs no processing or cannot be used.
    pub fn cache_key(&self) -> Option<String> {
        let processing = self.processing().ok()?;
        if (processing.tempo - 1.0).abs() <= EPSILON && (processing.pitch_ratio - 1.0).abs() <= EPSILON {
            return None;
        }
        Some(format!(
            "tempo{:.4}-pitch{:.4}",
            processing.tempo, processing.pitch_ratio
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_keeps_the_pitch() {
        let processing = Speed {
            rate: 0.75,
            ..Speed::default()
        }
        .processing()
        .unwrap();
        assert_eq!(
            processing,
            Processing {
                tempo: 0.75,
                pitch_ratio: 1.0,
                needs_stretching: true
            }
        );
        let normal = Speed::default().processing().unwrap();
        assert!(!normal.needs_stretching);
    }

    #[test]
    fn following_the_speed_only_resamples() {
        let processing = Speed {
            rate: 1.5,
            pitch: Pitch::FollowSpeed,
        }
        .processing()
        .unwrap();
        assert_eq!(
            processing,
            Processing {
                tempo: 1.5,
                pitch_ratio: 1.5,
                needs_stretching: false
            }
        );
    }

    #[test]
    fn a_pitch_shift_is_set_in_semitones() {
        let up = Speed {
            rate: 1.0,
            pitch: Pitch::Shift(12.0),
        }
        .processing()
        .unwrap();
        assert_eq!(up.pitch_ratio, 2.0);
        assert!(up.needs_stretching);
        let matched = Speed {
            rate: 2.0,
            pitch: Pitch::Shift(12.0),
        }
        .processing()
        .unwrap();
        assert!(!matched.needs_stretching);
    }

    #[test]
    fn rates_and_shifts_out_of_range_are_refused() {
        assert_eq!(
            Speed {
                rate: 0.1,
                ..Speed::default()
            }
            .processing(),
            Err(Invalid::Rate(0.1))
        );
        assert!(
            Speed {
                rate: f64::NAN,
                ..Speed::default()
            }
            .processing()
            .is_err()
        );
        let shift = Speed {
            rate: 1.0,
            pitch: Pitch::Shift(13.0),
        };
        assert_eq!(shift.processing(), Err(Invalid::Semitones(13.0)));
        assert!(
            Speed {
                rate: 1.0,
                pitch: Pitch::Shift(f64::NAN)
            }
            .processing()
            .is_err()
        );
    }

    #[test]
    fn cache_keys_tell_speeds_apart() {
        assert_eq!(Speed::default().cache_key(), None);
        let slow = Speed {
            rate: 0.75,
            pitch: Pitch::Keep,
        };
        assert_eq!(slow.cache_key().as_deref(), Some("tempo0.7500-pitch1.0000"));
        assert_ne!(
            slow.cache_key(),
            Speed {
                rate: 0.75,
                pitch: Pitch::FollowSpeed
            }
            .cache_key()
        );
        assert_eq!(Speed { rate: 9.0, ..slow }.cache_key(), None);
    }

    #[test]
    fn speeds_read_as_json() {
        let speed: Speed =
            serde_json::from_str(r#"{"rate": 0.5, "pitch": {"mode": "shift", "semitones": -3}}"#).unwrap_or_default();
        assert_eq!(speed.pitch, Pitch::Shift(-3.0));
        let plain: Speed = serde_json::from_str(r#"{"rate": 0.5}"#).unwrap_or_default();
        assert_eq!(plain.pitch, Pitch::Keep);
        assert_eq!(
            serde_json::to_string(&Pitch::FollowSpeed).unwrap_or_default(),
            r#"{"mode":"follow_speed"}"#
        );
    }
}
