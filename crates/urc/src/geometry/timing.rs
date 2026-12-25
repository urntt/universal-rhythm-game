//! Movement along a connected slide with one duration for the path or one per segment.

use urg_core::{Rational, TempoError, TempoMap};

use super::{Path, slide_path};
use crate::ring::{Key, SlideDuration, SlideSegment, SlideTrack};

/// A continuous stretch of a slide traveled at a constant speed.
#[derive(Clone, Debug, PartialEq)]
pub struct SlideSection {
    /// The beat when this movement begins, after the previous section or the wait.
    pub start: Rational,
    /// The last beat of this movement.
    pub end: Rational,
    /// Shape of the section, traversed by arc length.
    pub path: Path,
}

/// Split a branch of a slide into independently timed sections.
///
/// `segments` is the track's own path or one of its fan branches. A total duration applies to
/// the entire path. Per-segment spans are read from left to right, including any tempo changes.
/// If a malformed track has the wrong number of spans, use their total for the complete path.
///
/// # Errors
///
/// Returns the first timing error when a beat or duration cannot be represented.
pub fn slide_sections(
    key: Key,
    segments: &[SlideSegment],
    track: &SlideTrack,
    head: Rational,
    tempo: &TempoMap,
) -> Result<Vec<SlideSection>, TempoError> {
    let start = track.wait.end_beat(head, tempo)?;
    if let SlideDuration::PerSegment(spans) = &track.duration
        && spans.len() == segments.len()
        && !spans.is_empty()
    {
        let mut sections = Vec::with_capacity(segments.len());
        let (mut from, mut beat) = (key, start);
        for (segment, span) in segments.iter().zip(spans) {
            let end = span.end_beat(beat, tempo)?.max(beat);
            sections.push(SlideSection {
                start: beat,
                end,
                path: slide_path(from, std::slice::from_ref(segment)),
            });
            beat = end;
            from = segment.end;
        }
        return Ok(sections);
    }
    let end = match &track.duration {
        SlideDuration::Total(span) => span.end_beat(start, tempo)?,
        duration => tempo.beat_at(
            tempo
                .seconds_at(start)?
                .checked_add(duration.total_seconds(start, tempo)?)?,
        )?,
    };
    Ok(vec![SlideSection {
        start,
        end: end.max(start),
        path: slide_path(key, segments),
    }])
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Joint {
    elapsed: f64,
    distance: f64,
}

/// Bidirectional conversion between elapsed time and distance along a slide, both as fractions in 0..=1.
/// The default is uniform motion along the entire path and needs no heap storage.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SlideTiming {
    joints: Vec<Joint>,
}

impl SlideTiming {
    /// Prepare a branch of a slide. For an ordinary path use `&track.segments` as `segments`.
    ///
    /// Only a connected slide with individually timed segments can have a change of speed.
    /// A stationary path, zero total duration or mismatched segment count uses uniform progress.
    ///
    /// # Errors
    ///
    /// Reports a timing error if exact segment boundaries cannot be represented.
    pub fn new(
        key: Key,
        segments: &[SlideSegment],
        track: &SlideTrack,
        head: Rational,
        tempo: &TempoMap,
    ) -> Result<Self, TempoError> {
        let SlideDuration::PerSegment(spans) = &track.duration else {
            return Ok(Self::default());
        };
        if segments.len() < 2 || spans.len() != segments.len() {
            return Ok(Self::default());
        }
        let sections = slide_sections(key, segments, track, head, tempo)?;
        let start = tempo.seconds_at(sections[0].start)?;
        let mut joints = Vec::with_capacity(sections.len() + 1);
        let mut distance = 0.0;
        let mut elapsed = 0.0;
        joints.push(Joint { elapsed, distance });
        for section in sections {
            distance += section.path.length();
            elapsed = tempo.seconds_at(section.end)?.checked_sub(start)?.to_f64();
            joints.push(Joint { elapsed, distance });
        }
        if distance <= 0.0 || elapsed <= 0.0 {
            return Ok(Self::default());
        }
        for joint in &mut joints {
            joint.elapsed /= elapsed;
            joint.distance /= distance;
        }
        Ok(Self { joints })
    }

    /// Fraction of the path traveled at this fraction of the movement time, excluding the initial wait.
    pub fn distance_at(&self, elapsed: f64) -> f64 {
        self.interpolate(elapsed, |joint| joint.elapsed, |joint| joint.distance)
    }

    /// Fraction of the movement time when the star reaches this fraction of the path.
    pub fn time_at(&self, distance: f64) -> f64 {
        self.interpolate(distance, |joint| joint.distance, |joint| joint.elapsed)
    }

    fn interpolate(&self, at: f64, from: fn(Joint) -> f64, to: fn(Joint) -> f64) -> f64 {
        let at = at.clamp(0.0, 1.0);
        if self.joints.is_empty() || at == 1.0 || at.is_nan() {
            return at;
        }
        // At a zero-duration or zero-distance section, continue from the last joint at the same coordinate.
        let right = self.joints.partition_point(|&joint| from(joint) <= at);
        let (a, b) = (self.joints[right - 1], self.joints[right]);
        let fraction = (at - from(a)) / (from(b) - from(a));
        to(a) + (to(b) - to(a)) * fraction
    }
}

#[cfg(test)]
mod tests;
