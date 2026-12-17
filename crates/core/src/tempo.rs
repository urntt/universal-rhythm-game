//! Tempo maps that convert between beats and seconds.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::Rational;

/// A BPM value that takes effect at a beat position.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct TempoChange {
    /// The beat at which the tempo starts. Beat 0 is the chart's time origin.
    pub beat: Rational,
    /// Beats per minute from this beat until the next change. Always positive.
    pub bpm: Rational,
}

/// Errors produced when building a [`TempoMap`].
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TempoError {
    /// The map has no tempo at all.
    #[error("the tempo map is empty")]
    Empty,
    /// The first change is not at beat 0.
    #[error("the first tempo change is at beat {0}, not at beat 0")]
    FirstChangeNotAtZero(Rational),
    /// A BPM value is zero or negative.
    #[error("BPM {bpm} at beat {beat} is not positive")]
    NonPositiveBpm {
        /// The beat of the change.
        beat: Rational,
        /// The rejected BPM.
        bpm: Rational,
    },
    /// Two changes are out of order or share a beat.
    #[error("tempo changes at beat {0} are not in strictly increasing order")]
    Unordered(Rational),
    /// The exact result of a conversion does not fit.
    #[error("tempo arithmetic overflowed")]
    Overflow,
}

impl From<crate::RationalError> for TempoError {
    fn from(_: crate::RationalError) -> Self {
        Self::Overflow
    }
}

/// A piecewise constant tempo, starting at beat 0.
///
/// Times before beat 0 extend the first tempo backwards, which is how lead-in notes and negative offsets work in
/// most formats. All conversions are exact.
///
/// The model only covers constant segments for now. Gradual tempo changes are reserved in the URC specification and
/// will extend this type without changing the meaning of existing data.
///
/// # Examples
///
/// ```
/// use urg_core::{Rational, TempoChange, TempoMap};
///
/// let map = TempoMap::new(vec![
///     TempoChange { beat: Rational::ZERO, bpm: Rational::from_integer(120) },
///     TempoChange { beat: Rational::from_integer(8), bpm: Rational::from_integer(240) },
/// ])
/// .unwrap();
/// assert_eq!(map.seconds_at(Rational::from_integer(10)).unwrap(), Rational::new(9, 2).unwrap());
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(try_from = "Vec<TempoChange>", into = "Vec<TempoChange>")]
#[cfg_attr(feature = "schema", schemars(with = "Vec<TempoChange>"))]
pub struct TempoMap {
    changes: Vec<TempoChange>,
    /// The time in seconds at which each change takes effect, worked out once so that a lookup is a binary search
    /// rather than a sum over every earlier change. It stops before the first start that does not fit, so it is
    /// shorter than `changes` when the later changes are out of reach.
    starts: Vec<Rational>,
}

const SECONDS_PER_MINUTE: Rational = Rational::from_integer(60);

impl TempoMap {
    /// Builds a tempo map from changes sorted by beat, the first at beat 0.
    ///
    /// # Errors
    ///
    /// Returns a [`TempoError`] when the list is empty, does not start at beat 0, is not strictly increasing, or
    /// contains a BPM that is not positive.
    pub fn new(changes: Vec<TempoChange>) -> Result<Self, TempoError> {
        let first = changes.first().ok_or(TempoError::Empty)?;
        if !first.beat.is_zero() {
            return Err(TempoError::FirstChangeNotAtZero(first.beat));
        }
        for change in &changes {
            if !change.bpm.is_positive() {
                return Err(TempoError::NonPositiveBpm {
                    beat: change.beat,
                    bpm: change.bpm,
                });
            }
        }
        for pair in changes.windows(2) {
            if pair[1].beat <= pair[0].beat {
                return Err(TempoError::Unordered(pair[1].beat));
            }
        }
        let mut starts = Vec::with_capacity(changes.len());
        let mut elapsed = Rational::ZERO;
        starts.push(elapsed);
        for pair in changes.windows(2) {
            let next = pair[1]
                .beat
                .checked_sub(pair[0].beat)
                .map_err(TempoError::from)
                .and_then(|beats| beats_to_seconds(beats, pair[0].bpm))
                .and_then(|length| Ok(elapsed.checked_add(length)?));
            let Ok(next) = next else {
                break;
            };
            elapsed = next;
            starts.push(elapsed);
        }
        Ok(Self { changes, starts })
    }

    /// The time at which the change at `index` takes effect.
    fn start(&self, index: usize) -> Result<Rational, TempoError> {
        self.starts.get(index).copied().ok_or(TempoError::Overflow)
    }

    /// Builds a map with one tempo for the whole chart.
    ///
    /// # Errors
    ///
    /// Returns [`TempoError::NonPositiveBpm`] when `bpm` is not positive.
    pub fn constant(bpm: Rational) -> Result<Self, TempoError> {
        Self::new(vec![TempoChange {
            beat: Rational::ZERO,
            bpm,
        }])
    }

    /// Returns the changes in beat order. The first is at beat 0.
    pub fn changes(&self) -> &[TempoChange] {
        &self.changes
    }

    fn segment_index(&self, beat: Rational) -> usize {
        // The first change is at beat 0 and earlier beats use it too.
        self.changes
            .partition_point(|change| change.beat <= beat)
            .saturating_sub(1)
    }

    /// Returns the BPM in effect at `beat`.
    pub fn bpm_at(&self, beat: Rational) -> Rational {
        self.changes[self.segment_index(beat)].bpm
    }

    /// Returns the time in seconds of `beat`, measured from beat 0.
    ///
    /// # Errors
    ///
    /// Returns [`TempoError::Overflow`] when the exact result does not fit.
    pub fn seconds_at(&self, beat: Rational) -> Result<Rational, TempoError> {
        let index = self.segment_index(beat);
        let segment = self.changes[index];
        let rest = beat.checked_sub(segment.beat)?;
        Ok(self.start(index)?.checked_add(beats_to_seconds(rest, segment.bpm)?)?)
    }

    /// Returns the beat at `seconds`, measured from beat 0. This is the inverse of [`TempoMap::seconds_at`].
    ///
    /// # Errors
    ///
    /// Returns [`TempoError::Overflow`] when the exact result does not fit.
    pub fn beat_at(&self, seconds: Rational) -> Result<Rational, TempoError> {
        // Times before 0 use the first change, and a time on a boundary uses the change that starts there.
        let index = self.starts.partition_point(|start| *start <= seconds).saturating_sub(1);
        if index + 1 < self.changes.len() && index + 1 == self.starts.len() {
            // The segment's end does not fit, so whether `seconds` falls in it or later cannot be told.
            return Err(TempoError::Overflow);
        }
        let change = self.changes[index];
        let rest = seconds.checked_sub(self.starts[index])?;
        Ok(change.beat.checked_add(seconds_to_beats(rest, change.bpm)?)?)
    }
}

/// Converts a length in beats at a fixed BPM to seconds.
///
/// # Errors
///
/// Returns [`TempoError::Overflow`] when the exact result does not fit, and [`TempoError::NonPositiveBpm`] when
/// `bpm` is zero.
pub fn beats_to_seconds(beats: Rational, bpm: Rational) -> Result<Rational, TempoError> {
    if bpm.is_zero() {
        return Err(TempoError::NonPositiveBpm {
            beat: Rational::ZERO,
            bpm,
        });
    }
    Ok(beats.checked_mul(SECONDS_PER_MINUTE)?.checked_div(bpm)?)
}

/// Converts seconds to a length in beats at a fixed BPM.
///
/// # Errors
///
/// Returns [`TempoError::Overflow`] when the exact result does not fit.
pub fn seconds_to_beats(seconds: Rational, bpm: Rational) -> Result<Rational, TempoError> {
    Ok(seconds.checked_mul(bpm)?.checked_div(SECONDS_PER_MINUTE)?)
}

impl TryFrom<Vec<TempoChange>> for TempoMap {
    type Error = TempoError;

    fn try_from(changes: Vec<TempoChange>) -> Result<Self, Self::Error> {
        Self::new(changes)
    }
}

impl From<TempoMap> for Vec<TempoChange> {
    fn from(map: TempoMap) -> Self {
        map.changes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn r(text: &str) -> Rational {
        text.parse().unwrap()
    }

    fn map(changes: &[(&str, &str)]) -> TempoMap {
        TempoMap::new(
            changes
                .iter()
                .map(|(beat, bpm)| TempoChange {
                    beat: r(beat),
                    bpm: r(bpm),
                })
                .collect(),
        )
        .unwrap()
    }

    #[test]
    fn constant_tempo_converts_both_ways() {
        let map = map(&[("0", "120")]);
        assert_eq!(map.seconds_at(r("8")).unwrap(), r("4"));
        assert_eq!(map.beat_at(r("4")).unwrap(), r("8"));
        assert_eq!(map.seconds_at(r("-2")).unwrap(), r("-1"));
    }

    #[test]
    fn changes_accumulate_previous_segments() {
        let map = map(&[("0", "120"), ("8", "240"), ("16", "60")]);
        assert_eq!(map.seconds_at(r("16")).unwrap(), r("6"));
        assert_eq!(map.seconds_at(r("17")).unwrap(), r("7"));
        assert_eq!(map.beat_at(r("6")).unwrap(), r("16"));
        assert_eq!(map.bpm_at(r("15.9")), r("240"));
        assert_eq!(map.bpm_at(r("16")), r("60"));
    }

    #[test]
    fn conversions_that_do_not_fit_are_overflows() {
        let tempo = map(&[("0", "120")]);
        let far = Rational::new(i128::MAX, 1).unwrap();
        assert_eq!(tempo.seconds_at(far), Err(TempoError::Overflow));
    }

    #[test]
    fn changes_beyond_reach_only_fail_lookups_that_need_them() {
        // The third change starts too late to be timed at 120 BPM, so it and every later change are out of reach.
        let far = Rational::new(i128::MAX / 2, 1).unwrap();
        let tempo = TempoMap::new(vec![
            TempoChange {
                beat: Rational::ZERO,
                bpm: r("60"),
            },
            TempoChange {
                beat: r("4"),
                bpm: r("120"),
            },
            TempoChange {
                beat: far,
                bpm: r("240"),
            },
        ])
        .unwrap();
        assert_eq!(tempo.seconds_at(r("2")).unwrap(), r("2"));
        assert_eq!(tempo.beat_at(r("3")).unwrap(), r("3"));
        assert_eq!(tempo.seconds_at(r("6")).unwrap(), r("5"));
        assert_eq!(tempo.seconds_at(far), Err(TempoError::Overflow));
        // From 4 s on the time falls in the second segment or later, and the end of that segment does not fit.
        assert_eq!(tempo.beat_at(r("4")), Err(TempoError::Overflow));
        assert_eq!(tempo.bpm_at(far), r("240"));
    }

    #[test]
    fn a_time_on_a_boundary_uses_the_change_that_starts_there() {
        let tempo = map(&[("0", "120"), ("8", "240")]);
        assert_eq!(tempo.beat_at(r("4")).unwrap(), r("8"));
        assert_eq!(tempo.beat_at(r("4.5")).unwrap(), r("10"));
        assert_eq!(tempo.beat_at(r("-1")).unwrap(), r("-2"));
    }

    #[test]
    fn rejects_invalid_maps() {
        assert_eq!(TempoMap::new(vec![]), Err(TempoError::Empty));
        assert!(matches!(
            TempoMap::constant(r("0")),
            Err(TempoError::NonPositiveBpm { .. })
        ));
        let unordered = vec![
            TempoChange {
                beat: r("0"),
                bpm: r("120"),
            },
            TempoChange {
                beat: r("0"),
                bpm: r("150"),
            },
        ];
        assert!(matches!(TempoMap::new(unordered), Err(TempoError::Unordered(_))));
        let late = vec![TempoChange {
            beat: r("1"),
            bpm: r("120"),
        }];
        assert!(matches!(TempoMap::new(late), Err(TempoError::FirstChangeNotAtZero(_))));
    }

    #[test]
    fn deserialization_validates() {
        let json = r#"[{"beat":"0","bpm":"120"},{"beat":"4","bpm":"0"}]"#;
        assert!(serde_json::from_str::<TempoMap>(json).is_err());
    }

    proptest! {
        #[test]
        fn beat_and_seconds_are_inverse(
            bpms in proptest::collection::vec(1i128..400, 1..6),
            gaps in proptest::collection::vec(1i128..64, 5),
            numer in -100i128..2000,
            denom in 1i128..48,
        ) {
            let mut beat = Rational::ZERO;
            let mut changes = Vec::new();
            for (index, bpm) in bpms.iter().enumerate() {
                changes.push(TempoChange { beat, bpm: Rational::new(*bpm, 1).unwrap() });
                beat += Rational::new(gaps[index % gaps.len()], 4).unwrap();
            }
            let map = TempoMap::new(changes).unwrap();
            let target = Rational::new(numer, denom).unwrap();
            let seconds = map.seconds_at(target).unwrap();
            prop_assert_eq!(map.beat_at(seconds).unwrap(), target);
        }
    }
}
