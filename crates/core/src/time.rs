//! Lengths of time that remember how the chart author anchored them.

use serde::{Deserialize, Serialize};

use crate::Rational;
use crate::tempo::{TempoError, TempoMap, beats_to_seconds, seconds_to_beats};

/// A length of time, such as the duration of a hold or the wait before a slide starts moving.
///
/// The variant records which value stays fixed when the tempo map is edited. A hold written as "three eighth notes
/// at 150 BPM" keeps its length in seconds even if the chart's BPM later changes, while a length in
/// [`Span::Beats`] stretches and shrinks with the tempo map.
///
/// # Examples
///
/// ```
/// use urg_core::{Rational, Span, TempoMap};
///
/// let tempo = TempoMap::constant(Rational::from_integer(120)).unwrap();
/// let hold = Span::FixedTempo { beats: Rational::new(3, 2).unwrap(), bpm: Rational::from_integer(150) };
/// assert_eq!(hold.seconds_from(Rational::ZERO, &tempo).unwrap(), Rational::new(3, 5).unwrap());
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Span {
    /// A length in beats that follows the tempo map from the start beat.
    Beats(Rational),
    /// A length in seconds that ignores the tempo map.
    Seconds(Rational),
    /// A length in beats measured at a fixed BPM. It ignores the tempo map, so it is a length in seconds written as
    /// beats.
    FixedTempo {
        /// The length in beats at `bpm`.
        beats: Rational,
        /// The BPM the beats are measured in.
        bpm: Rational,
    },
}

impl Span {
    /// A zero length.
    pub const ZERO: Self = Self::Beats(Rational::ZERO);

    /// Returns the length in seconds when it starts at `start` (a beat position on `tempo`).
    ///
    /// # Errors
    ///
    /// Returns [`TempoError::Overflow`] when the exact result does not fit, and [`TempoError::NonPositiveBpm`] for
    /// a fixed tempo of zero.
    pub fn seconds_from(&self, start: Rational, tempo: &TempoMap) -> Result<Rational, TempoError> {
        match *self {
            Self::Beats(beats) => {
                let end = start.checked_add(beats)?;
                Ok(tempo.seconds_at(end)?.checked_sub(tempo.seconds_at(start)?)?)
            }
            Self::Seconds(seconds) => Ok(seconds),
            Self::FixedTempo { beats, bpm } => beats_to_seconds(beats, bpm),
        }
    }

    /// Returns the beat at which the length ends when it starts at `start`.
    ///
    /// # Errors
    ///
    /// Returns [`TempoError::Overflow`] when the exact result does not fit.
    pub fn end_beat(&self, start: Rational, tempo: &TempoMap) -> Result<Rational, TempoError> {
        match *self {
            Self::Beats(beats) => Ok(start.checked_add(beats)?),
            _ => {
                let seconds = tempo.seconds_at(start)?.checked_add(self.seconds_from(start, tempo)?)?;
                tempo.beat_at(seconds)
            }
        }
    }

    /// Returns the length in beats at a fixed `bpm`, whatever the variant.
    ///
    /// # Errors
    ///
    /// Returns [`TempoError::Overflow`] when the exact result does not fit.
    pub fn beats_at_bpm(&self, start: Rational, tempo: &TempoMap, bpm: Rational) -> Result<Rational, TempoError> {
        seconds_to_beats(self.seconds_from(start, tempo)?, bpm)
    }

    /// Returns `true` when the length is below zero, which ends it before it starts.
    pub fn is_negative(&self) -> bool {
        match *self {
            Self::Beats(value) | Self::Seconds(value) => value.is_negative(),
            Self::FixedTempo { beats, bpm } => !beats.is_zero() && beats.is_negative() != bpm.is_negative(),
        }
    }

    /// Returns `true` when the length is zero.
    pub fn is_zero(&self) -> bool {
        match *self {
            Self::Beats(value) | Self::Seconds(value) => value.is_zero(),
            Self::FixedTempo { beats, .. } => beats.is_zero(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TempoChange;

    fn r(text: &str) -> Rational {
        text.parse().unwrap()
    }

    fn tempo() -> TempoMap {
        TempoMap::new(vec![
            TempoChange {
                beat: r("0"),
                bpm: r("120"),
            },
            TempoChange {
                beat: r("4"),
                bpm: r("240"),
            },
        ])
        .unwrap()
    }

    #[test]
    fn beats_follow_tempo_changes() {
        // Two beats at 120 BPM, then two at 240 BPM.
        assert_eq!(Span::Beats(r("4")).seconds_from(r("2"), &tempo()).unwrap(), r("3/2"));
        assert_eq!(Span::Beats(r("4")).end_beat(r("2"), &tempo()).unwrap(), r("6"));
    }

    #[test]
    fn a_length_is_negative_when_it_ends_before_it_starts() {
        assert!(Span::Seconds(r("-1/2")).is_negative() && Span::Beats(r("-1")).is_negative());
        let fixed = |beats: &str, bpm: &str| Span::FixedTempo {
            beats: r(beats),
            bpm: r(bpm),
        };
        assert!(fixed("-1", "120").is_negative() && fixed("1", "-120").is_negative());
        assert!(!fixed("-1", "-120").is_negative() && !fixed("0", "-120").is_negative());
        assert!(!Span::ZERO.is_negative() && !Span::Seconds(r("1")).is_negative());
    }

    #[test]
    fn any_length_can_be_measured_at_a_fixed_bpm() {
        // Four beats from beat 2 take 1.5 seconds, which is three beats at 120 BPM.
        assert_eq!(
            Span::Beats(r("4")).beats_at_bpm(r("2"), &tempo(), r("120")).unwrap(),
            r("3")
        );
        assert_eq!(
            Span::Seconds(r("1")).beats_at_bpm(r("0"), &tempo(), r("60")).unwrap(),
            r("1")
        );
    }

    #[test]
    fn fixed_lengths_ignore_tempo_changes() {
        let span = Span::FixedTempo {
            beats: r("4"),
            bpm: r("120"),
        };
        assert_eq!(span.seconds_from(r("2"), &tempo()).unwrap(), r("2"));
        // One second at 120 BPM reaches beat 4, the other second covers four beats at 240 BPM.
        assert_eq!(span.end_beat(r("2"), &tempo()).unwrap(), r("8"));
        assert_eq!(Span::Seconds(r("1/2")).end_beat(r("0"), &tempo()).unwrap(), r("1"));
    }

    #[test]
    fn vision_example_keeps_slide_duration_when_bpm_changes() {
        // VISION.md: a slide starts moving at beat 8 and moves for one second. Changing the whole chart from
        // 120 to 150 BPM moves its start from 4 s to 3.2 s but keeps the one-second duration.
        let duration = Span::Seconds(r("1"));
        for (bpm, start, end) in [("120", "4", "5"), ("150", "3.2", "4.2")] {
            let tempo = TempoMap::constant(r(bpm)).unwrap();
            let start_seconds = tempo.seconds_at(r("8")).unwrap();
            assert_eq!(start_seconds, r(start));
            assert_eq!(start_seconds + duration.seconds_from(r("8"), &tempo).unwrap(), r(end));
        }
    }

    #[test]
    fn serializes_with_unit_names() {
        let json = serde_json::to_string(&Span::FixedTempo {
            beats: r("3/2"),
            bpm: r("150"),
        })
        .unwrap();
        assert_eq!(json, r#"{"fixed_tempo":{"beats":"3/2","bpm":"150"}}"#);
        let span: Span = serde_json::from_str(r#"{"seconds":"1.5"}"#).unwrap();
        assert_eq!(span, Span::Seconds(r("3/2")));
    }
}
