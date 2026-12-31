//! Sounds that follow the beat, the notes or other moments of a chart (D225), as VISION's multiple tracks and audio
//! events ask: "audio events can be triggered following the BPM, notes or other events".
//!
//! A [`Cue`] plays one sound each time its [`Trigger`] fires: every so many beats ([`Trigger::Beats`]), at given
//! beats ([`Trigger::At`]), or at every moment of the chart whose tag matches ([`Trigger::Tags`]), such as each Tap
//! or the start of each line animation. The host lists those moments as [`Moment`]s; [`schedule`] lists the sounds
//! to start in a stretch of beats. Everything is in beats, so a cue keeps to the music through tempo changes, and
//! the host turns beats into seconds with the chart's timing.
//!
//! Scheduling depends only on the stretch asked for, so a seek or a loop finds the same sounds.
//!
//! ```
//! use urg_audio::cues::{Cue, Moment, Trigger, schedule};
//!
//! // A cowbell on every second beat from beat 4, and a clap on every Tap.
//! let cowbell = Cue::new("cowbell", Trigger::Beats { every: 2.0, from: 4.0, to: None });
//! let clap = Cue::new("clap", Trigger::Tags { tags: vec!["note.tap".into()] });
//! let moments = [Moment::new(5.0, "note.tap"), Moment::new(5.5, "note.hold")];
//! let plays = schedule(&[cowbell, clap], &moments, 0.0, 8.0).unwrap();
//! let heard: Vec<(f64, &str)> = plays.iter().map(|play| (play.beat, play.sound.as_str())).collect();
//! assert_eq!(heard, [(4.0, "cowbell"), (5.0, "clap"), (6.0, "cowbell")]);
//! ```

use serde::{Deserialize, Serialize};

/// The shortest gap between two beats of [`Trigger::Beats`]: a 1/64 note, finer than any chart's grid.
pub const MIN_EVERY: f64 = 1.0 / 16.0;

/// The most sounds one [`schedule`] call lists, so a stretch asked for by mistake can't fill memory.
pub const MAX_PLAYS: usize = 65_536;

/// The quietest and loudest a cue may be, in decibels, as for mix clips.
pub const DB_RANGE: (f64, f64) = (-60.0, 12.0);

/// When a cue plays.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Trigger {
    /// Every `every` beats from beat `from`, up to beat `to` when given, so it follows the BPM.
    Beats {
        /// Beats between two sounds, at least [`MIN_EVERY`].
        every: f64,
        /// The beat of the first sound.
        from: f64,
        /// The last beat that may have a sound, or none to keep going.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        to: Option<f64>,
    },
    /// At each of these beats.
    At {
        /// The beats.
        beats: Vec<f64>,
    },
    /// At each moment whose tag is one of `tags`, or starts with one of them and a dot: `note` matches
    /// `note.tap` and `note.hold`, while `note.tap` matches only Taps. An empty list matches nothing.
    Tags {
        /// The tags to follow.
        tags: Vec<String>,
    },
}

/// A sound that plays when its trigger fires.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    /// The sound's resource ID.
    pub sound: String,
    /// When it plays.
    pub trigger: Trigger,
    /// Beats from the moment the trigger fires to the sound, negative for earlier, such as a riser that has to end
    /// on the beat.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub offset: f64,
    /// The volume in decibels, from [`DB_RANGE`].
    #[serde(default, skip_serializing_if = "is_zero")]
    pub db: f64,
    /// Where it sits, from -1 (left) to 1 (right).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub pan: f64,
}

fn is_zero(value: &f64) -> bool {
    *value == 0.0
}

impl Cue {
    /// A cue that plays `sound` when `trigger` fires, on time, at full volume and in the middle.
    pub fn new(sound: impl Into<String>, trigger: Trigger) -> Self {
        Self {
            sound: sound.into(),
            trigger,
            offset: 0.0,
            db: 0.0,
            pan: 0.0,
        }
    }

    /// The first setting out of range, if any.
    ///
    /// # Errors
    ///
    /// [`Invalid`] naming the setting: an `every` below [`MIN_EVERY`], a beat, `from`, `to` or offset that is not
    /// a finite number, a `to` before `from`, a volume outside [`DB_RANGE`] or a pan outside -1 to 1.
    pub fn check(&self) -> Result<(), Invalid> {
        let invalid = |field| Err(Invalid { field });
        if !self.offset.is_finite() {
            return invalid("offset");
        }
        if !(DB_RANGE.0..=DB_RANGE.1).contains(&self.db) {
            return invalid("volume");
        }
        if !(-1.0..=1.0).contains(&self.pan) {
            return invalid("pan");
        }
        match &self.trigger {
            Trigger::Beats { every, from, to } => {
                if every.is_nan() || *every < MIN_EVERY || every.is_infinite() {
                    return invalid("every");
                }
                if !from.is_finite() {
                    return invalid("from");
                }
                if to.is_some_and(|to| !to.is_finite() || to < *from) {
                    return invalid("to");
                }
            }
            Trigger::At { beats } => {
                if !beats.iter().all(|beat| beat.is_finite()) {
                    return invalid("beats");
                }
            }
            Trigger::Tags { .. } => {}
        }
        Ok(())
    }
}

/// A cue setting out of range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("the cue {field} is out of range")]
pub struct Invalid {
    /// The setting, such as "every".
    pub field: &'static str,
}

/// Why [`schedule`] listed nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ScheduleError {
    /// A cue has a setting out of range.
    #[error("cue {index}: {error}")]
    Cue {
        /// The cue's place in the list.
        index: usize,
        /// The setting.
        error: Invalid,
    },
    /// The stretch would hold more than [`MAX_PLAYS`] sounds; ask for a shorter one.
    #[error("more than {MAX_PLAYS} sounds would play; schedule a shorter stretch")]
    TooMany,
}

/// A moment of the chart that cues can follow, such as a note or the start of an animation event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Moment {
    /// The beat.
    pub beat: f64,
    /// What happens, as dotted words such as `note.tap`, `note.hold.end` or `event.move_x`. The host picks the
    /// tags it offers; URG's players use `note.` and the note kind, and `event.` and the animated property.
    pub tag: String,
}

impl Moment {
    /// A moment at `beat` tagged `tag`.
    pub fn new(beat: f64, tag: impl Into<String>) -> Self {
        Self { beat, tag: tag.into() }
    }
}

/// A sound to start.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Play {
    /// The beat to start at, the trigger's beat plus the cue's offset.
    pub beat: f64,
    /// The sound's resource ID.
    pub sound: String,
    /// The volume in decibels.
    pub db: f64,
    /// Where it sits, from -1 to 1.
    pub pan: f64,
    /// Which cue it comes from, by its place in the list.
    pub cue: usize,
}

/// Whether `tag` is `wanted` or starts with `wanted` and a dot.
fn matches(tag: &str, wanted: &str) -> bool {
    tag.strip_prefix(wanted)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
        && !wanted.is_empty()
}

/// The sounds that start from beat `from` up to but not including beat `to`, in order of their beat, with sounds
/// at the same beat in the order of their cues. A sound counts where it starts, offset included, so a stretch that
/// ends where the next begins lists each sound once.
///
/// # Errors
///
/// [`ScheduleError::Cue`] for the first cue out of range, and [`ScheduleError::TooMany`] when more than
/// [`MAX_PLAYS`] sounds would start.
pub fn schedule(cues: &[Cue], moments: &[Moment], from: f64, to: f64) -> Result<Vec<Play>, ScheduleError> {
    for (index, cue) in cues.iter().enumerate() {
        cue.check().map_err(|error| ScheduleError::Cue { index, error })?;
    }
    let mut plays = Vec::new();
    if from.is_nan() || to.is_nan() || to <= from {
        return Ok(plays);
    }
    for (index, cue) in cues.iter().enumerate() {
        let mut push = |beat: f64| {
            let start = beat + cue.offset;
            if (from..to).contains(&start) {
                if plays.len() == MAX_PLAYS {
                    return Err(ScheduleError::TooMany);
                }
                plays.push(Play {
                    beat: start,
                    sound: cue.sound.clone(),
                    db: cue.db,
                    pan: cue.pan,
                    cue: index,
                });
            }
            Ok(())
        };
        match &cue.trigger {
            Trigger::Beats {
                every,
                from: first,
                to: last,
            } => {
                // Only the beats whose sound can land in the stretch are visited.
                let earliest = ((from - cue.offset - first) / every).ceil().max(0.0);
                let mut latest = ((to - cue.offset - first) / every).ceil();
                // A cue that ends inside the stretch has no beats past its end to count against the limit.
                if let Some(last) = last {
                    latest = latest.min(((last - first) / every).floor() + 1.0);
                }
                let latest = latest.max(earliest);
                let count = latest - earliest;
                if count > MAX_PLAYS as f64 {
                    return Err(ScheduleError::TooMany);
                }
                // Counted with an integer, so steps too far out for a float to tell apart still end.
                #[expect(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "checked above")]
                for step in 0..count as usize {
                    let beat = first + (earliest + step as f64) * every;
                    if last.is_some_and(|last| beat > last) {
                        break;
                    }
                    push(beat)?;
                }
            }
            Trigger::At { beats } => {
                for beat in beats {
                    push(*beat)?;
                }
            }
            Trigger::Tags { tags } => {
                for moment in moments {
                    if moment.beat.is_finite() && tags.iter().any(|wanted| matches(&moment.tag, wanted)) {
                        push(moment.beat)?;
                    }
                }
            }
        }
    }
    plays.sort_by(|a, b| a.beat.total_cmp(&b.beat).then(a.cue.cmp(&b.cue)));
    Ok(plays)
}

#[cfg(test)]
mod tests;
