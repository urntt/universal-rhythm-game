//! Changing a chart's tempo or offset while choosing what stays put (D229).
//!
//! VISION's time system lets the chart author decide, when the tempo changes, which values stay the same. A chart
//! keeps its notes and animations on beats, so a new tempo moves them in time; that is
//! [`Keep::Beats`], the same as replacing the timing alone. [`Keep::Seconds`] instead keeps everything where it
//! sounds: each beat is moved so that it falls at the same audio time under the new tempo and offset. Lengths
//! given in seconds or at a fixed tempo ([`Span::Seconds`] and [`Span::FixedTempo`]) already keep their length in
//! time either way; lengths in beats are changed so that they still end at the same time.
//!
//! Time signatures belong to the timing: the ones in the new timing are used as they are, in the new beats (D230).
//!
//! With [`Retime::snap`], every moved beat is rounded to the nearest line of a grid, counted from each bar line
//! under the new time signatures ([`Grid::snap_in_bars`], D238), so the chart stays readable; the notes then move
//! by up to half a grid step.
//!
//! ```
//! use urg_core::{Rational, TempoMap};
//! use urg_editor::retime::{Keep, Retime, retime};
//! use urg_urc::{Chart, Timing};
//!
//! let mut chart = Chart::new("master", Rational::from(120));
//! let ring = chart.ring.get_or_insert_with(Default::default);
//! ring.notes.push(serde_json::from_str(r#"{"id": 1, "beat": "8", "type": "tap", "key": 1}"#).unwrap());
//! let faster = Timing {
//!     offset: Rational::ZERO,
//!     tempo: TempoMap::constant(Rational::from(150)).unwrap(),
//!     meters: Vec::new(),
//! };
//! let rule = Retime { keep: Keep::Seconds, snap: None };
//! let moved = retime(&chart, faster, rule).unwrap();
//! // Beat 8 at 120 BPM is 4 seconds in, which is beat 10 at 150 BPM.
//! assert_eq!(moved.ring.unwrap().notes[0].beat, Rational::from(10));
//! ```

use serde::{Deserialize, Serialize};
use thiserror::Error;
use urg_core::{Rational, Span, TempoError};
use urg_urc::line::Event;
use urg_urc::ring::{RingNoteKind, SlideDuration};
use urg_urc::{Chart, Timing};

use crate::snap::{Grid, SnapError};

/// What stays the same when a chart's timing changes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// Notes and animations stay on their beats and move in time with the new tempo.
    #[default]
    Beats,
    /// Notes and animations stay at the same audio time, and move to new beats.
    Seconds,
}

/// How [`retime`] moves a chart.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(schemars::JsonSchema))]
pub struct Retime {
    /// What stays the same.
    pub keep: Keep,
    /// A grid to round moved beats to, in divisions per beat. Only used with [`Keep::Seconds`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snap: Option<Grid>,
}

/// Why a chart could not be retimed.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RetimeError {
    /// The time of an object does not fit as an exact fraction under the old or the new timing.
    #[error("{what} cannot be moved: {source}")]
    Time {
        /// The object, such as `ring note 12` or `line 3 event`.
        what: String,
        /// Why.
        source: TempoError,
    },
    /// A moved beat could not be rounded to the grid.
    #[error("{what} cannot be rounded to the grid: {source}")]
    Snap {
        /// The object.
        what: String,
        /// Why.
        source: SnapError,
    },
}

/// Returns `chart` with `timing` in place of its own, moved as `rule` says. See the [module documentation](self).
///
/// # Errors
///
/// [`RetimeError::Time`] when the time of an object does not fit under the old or new timing, and
/// [`RetimeError::Snap`] when a moved beat can't be rounded to the grid.
pub fn retime(chart: &Chart, timing: Timing, rule: Retime) -> Result<Chart, RetimeError> {
    let mut moved = chart.clone();
    moved.timing = timing;
    if rule.keep == Keep::Beats {
        return Ok(moved);
    }
    let mover = Mover {
        old: &chart.timing,
        new: &moved.timing,
        snap: rule.snap,
    };
    if let Some(ring) = &mut moved.ring {
        for note in &mut ring.notes {
            let what = || format!("ring note {}", note.id);
            let old_beat = note.beat;
            note.beat = mover.beat(old_beat, &what)?;
            match &mut note.kind {
                RingNoteKind::Hold { duration, .. } | RingNoteKind::TouchHold { duration, .. } => {
                    *duration = mover.span(*duration, old_beat, note.beat, &what)?.0;
                }
                RingNoteKind::Slide { tracks, .. } => {
                    for track in tracks {
                        let (wait, old_from, new_from) = mover.span(track.wait, old_beat, note.beat, &what)?;
                        track.wait = wait;
                        match &mut track.duration {
                            SlideDuration::Total(span) => *span = mover.span(*span, old_from, new_from, &what)?.0,
                            SlideDuration::PerSegment(spans) => {
                                let (mut old_from, mut new_from) = (old_from, new_from);
                                for span in spans {
                                    (*span, old_from, new_from) = mover.span(*span, old_from, new_from, &what)?;
                                }
                            }
                        }
                    }
                }
                RingNoteKind::Tap { .. } | RingNoteKind::Touch { .. } | RingNoteKind::Raw { .. } => {}
            }
        }
        for change in &mut ring.speed_changes {
            change.beat = mover.beat(change.beat, &|| "ring speed change".to_owned())?;
        }
    }
    if let Some(lines) = &mut moved.lines {
        for line in &mut lines.lines {
            let id = line.id;
            for note in &mut line.notes {
                let what = || format!("line note {}", note.id);
                note.beat = mover.beat(note.beat, &what)?;
                note.end_beat = mover.beat(note.end_beat, &what)?;
            }
            let events = line
                .layers
                .iter_mut()
                .chain(line.judge_layers.iter_mut().flatten())
                .flat_map(|layer| {
                    [
                        &mut layer.move_x,
                        &mut layer.move_y,
                        &mut layer.rotate,
                        &mut layer.alpha,
                        &mut layer.speed,
                    ]
                })
                .chain([
                    &mut line.extended.scale_x,
                    &mut line.extended.scale_y,
                    &mut line.extended.color,
                    &mut line.extended.text,
                    &mut line.extended.incline,
                ])
                .flatten();
            for event in events {
                move_event(&mover, event, &|| format!("line {id} event"))?;
            }
        }
    }
    Ok(moved)
}

fn move_event(mover: &Mover<'_>, event: &mut Event, what: &dyn Fn() -> String) -> Result<(), RetimeError> {
    event.start = mover.beat(event.start, what)?;
    event.end = mover.beat(event.end, what)?;
    Ok(())
}

/// Moves beats from the old timing to the new one, keeping their audio time.
struct Mover<'a> {
    old: &'a Timing,
    new: &'a Timing,
    snap: Option<Grid>,
}

impl Mover<'_> {
    /// The beat under the new timing at the audio time of `beat` under the old one, rounded to the grid.
    fn beat(&self, beat: Rational, what: &dyn Fn() -> String) -> Result<Rational, RetimeError> {
        let time = |source| RetimeError::Time { what: what(), source };
        let seconds = self.old.audio_seconds_at(beat).map_err(time)?;
        let tempo_seconds = seconds
            .checked_sub(self.new.offset)
            .map_err(|error| time(TempoError::from(error)))?;
        let moved = self.new.tempo.beat_at(tempo_seconds).map_err(time)?;
        match self.snap {
            Some(grid) => grid
                .snap_in_bars(&self.new.meters, moved)
                .map_err(|source| RetimeError::Snap { what: what(), source }),
            None => Ok(moved),
        }
    }

    /// A length that starts at `old_from` under the old timing and at `new_from` under the new one, kept the same
    /// length in time, with where it ends under each timing.
    fn span(
        &self,
        span: Span,
        old_from: Rational,
        new_from: Rational,
        what: &dyn Fn() -> String,
    ) -> Result<(Span, Rational, Rational), RetimeError> {
        let time = |source| RetimeError::Time { what: what(), source };
        let old_end = span.end_beat(old_from, &self.old.tempo).map_err(time)?;
        match span {
            Span::Beats(_) => {
                let new_end = self.beat(old_end, what)?;
                let beats = new_end
                    .checked_sub(new_from)
                    .map_err(|error| time(TempoError::from(error)))?;
                // Rounding both ends can't make a length negative, since rounding keeps order; it can make it 0.
                Ok((Span::Beats(beats), old_end, new_end))
            }
            Span::Seconds(_) | Span::FixedTempo { .. } => {
                let new_end = span.end_beat(new_from, &self.new.tempo).map_err(time)?;
                Ok((span, old_end, new_end))
            }
        }
    }
}

#[cfg(test)]
mod tests;
