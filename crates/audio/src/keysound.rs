//! Sounds that notes trigger (D197), as VISION's multiple tracks and audio events describe interactive music: key
//! sounds that the player's hits play, and the assist sound at each note's chart time.
//!
//! A charter decides, per sound, whether it follows the actual input or the chart time ([`Trigger`]), whether a
//! missed note still plays it ([`OnMiss`]), and whether a hold keeps it playing only while held ([`Length`]).
//! [`plan`] turns one note's outcome into when the host starts and stops the sound. [`Modulation`] maps the progress
//! along a slide to pitch, volume or pan.
//!
//! ```
//! use urg_audio::keysound::{Length, Note, OnMiss, Outcome, Play, Rule, Trigger, plan};
//!
//! let piano = Rule { length: Length::Held, ..Rule::default() };
//! let hold = Note { time: 10.0, end: Some(12.0) };
//! // Hit 20 ms late, let go half a second early: the sound follows the hand.
//! let play = plan(&piano, hold, Outcome::Hit { at: 10.02, released: Some(11.5) }).unwrap();
//! assert_eq!((play.start, play.stop), (10.02, Some(11.5)));
//! assert_eq!(plan(&piano, hold, Outcome::Miss), None);
//!
//! // The assist sound plays at the chart time whatever the player does.
//! assert_eq!(plan(&Rule::ASSIST, hold, Outcome::Miss).unwrap().start, 10.0);
//! ```

use serde::{Deserialize, Serialize};

#[cfg(test)]
mod tests;

/// How long a sound fades out when a release stops it early, in seconds, unless the rule says otherwise.
pub const DEFAULT_FADE_OUT: f64 = 0.05;

/// The longest fade-out a rule may set, in seconds.
pub const MAX_FADE_OUT: f64 = 2.0;

/// The widest pitch change a slide may make, in semitones either way, as for the playback pitch setting.
pub const MAX_SEMITONES: f64 = 12.0;

/// What starts the sound.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    /// The player's hit, when it happens, so early and late hits sound early and late.
    #[default]
    Input,
    /// The note's time in the chart, so the music stays in time whatever the hit's timing.
    Chart,
}

/// What a missed note does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OnMiss {
    /// Nothing plays, so a miss is heard as a gap.
    #[default]
    Silent,
    /// The sound plays at the note's chart time anyway, so the melody stays whole.
    Play,
}

/// How long the sound lasts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Length {
    /// The whole sample plays out.
    #[default]
    Whole,
    /// On a hold, the sound stops when the player lets go or the hold ends, whichever comes first. On other notes
    /// it is the same as [`Length::Whole`].
    Held,
}

/// How one sound reacts to its note.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    /// What starts it.
    pub trigger: Trigger,
    /// What a miss does.
    pub on_miss: OnMiss,
    /// How long it lasts.
    pub length: Length,
    /// How long it fades out when stopped early, in seconds.
    pub fade_out: f64,
}

impl Default for Rule {
    /// A key sound: played by the hit as it happens, silent on a miss, played out in full.
    fn default() -> Self {
        Self {
            trigger: Trigger::Input,
            on_miss: OnMiss::Silent,
            length: Length::Whole,
            fade_out: DEFAULT_FADE_OUT,
        }
    }
}

impl Rule {
    /// The assist sound, which marks each note's chart time for comparing with one's own timing.
    pub const ASSIST: Self = Self {
        trigger: Trigger::Chart,
        on_miss: OnMiss::Play,
        length: Length::Whole,
        fade_out: DEFAULT_FADE_OUT,
    };

    /// Whether the fade-out is a number from 0 to [`MAX_FADE_OUT`].
    pub fn is_valid(&self) -> bool {
        (0.0..=MAX_FADE_OUT).contains(&self.fade_out)
    }
}

/// A note that carries a sound, in song seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Note {
    /// When it should be hit.
    pub time: f64,
    /// When a hold ends, or `None` for a note without length.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end: Option<f64>,
}

/// What happened to a note, in song seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum Outcome {
    /// The player hit it.
    Hit {
        /// When the hit was.
        at: f64,
        /// When a hold was let go, or `None` when it was held to the end or is not a hold.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        released: Option<f64>,
    },
    /// The player missed it.
    Miss,
}

/// When to play a sound, in song seconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Play {
    /// When it starts.
    pub start: f64,
    /// When it stops, or `None` to play the whole sample.
    pub stop: Option<f64>,
    /// How long it fades out at `stop`, in seconds.
    pub fade_out: f64,
}

/// When `rule` plays the sound of `note` after `outcome`, or `None` when it stays silent. Times that are not finite
/// give `None`, so a broken input never plays a sound at an arbitrary time.
pub fn plan(rule: &Rule, note: Note, outcome: Outcome) -> Option<Play> {
    if !note.time.is_finite() || note.end.is_some_and(|end| !end.is_finite()) {
        return None;
    }
    let fade_out = rule.fade_out.clamp(0.0, MAX_FADE_OUT);
    let (start, released) = match outcome {
        Outcome::Hit { at, released } => {
            if !at.is_finite() || released.is_some_and(|time| !time.is_finite()) {
                return None;
            }
            let start = match rule.trigger {
                Trigger::Input => at,
                Trigger::Chart => note.time,
            };
            (start, released)
        }
        Outcome::Miss => match rule.on_miss {
            OnMiss::Silent => return None,
            OnMiss::Play => (note.time, None),
        },
    };
    let stop = match (rule.length, note.end) {
        (Length::Held, Some(end)) => {
            let stop = released.map_or(end, |released| released.min(end));
            // Letting go before a sound that follows the chart starts would give a negative length.
            if stop <= start {
                return None;
            }
            Some(stop)
        }
        _ => None,
    };
    Some(Play { start, stop, fade_out })
}

/// What a slide's progress changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The pitch, in semitones, from -12 to 12.
    Pitch,
    /// The volume, from 0 (silent) to 1 (as recorded).
    Volume,
    /// The pan, from -1 (left) to 1 (right).
    Pan,
}

impl Target {
    /// The values it takes, as the smallest and largest.
    pub const fn range(self) -> (f64, f64) {
        match self {
            Self::Pitch => (-MAX_SEMITONES, MAX_SEMITONES),
            Self::Volume => (0.0, 1.0),
            Self::Pan => (-1.0, 1.0),
        }
    }
}

/// A change in pitch, volume or pan along a slide, from its start to its end.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Modulation {
    /// What changes.
    pub target: Target,
    /// The value at the start of the slide.
    pub from: f64,
    /// The value at its end.
    pub to: f64,
}

impl Modulation {
    /// Whether both ends are within the target's range.
    pub fn is_valid(&self) -> bool {
        let (min, max) = self.target.range();
        [self.from, self.to].iter().all(|value| (min..=max).contains(value))
    }

    /// The value at `progress` along the slide, from 0 at its start to 1 at its end, changing evenly between them.
    /// Progress outside that range holds the nearest end, and values stay within the target's range.
    pub fn at(&self, progress: f64) -> f64 {
        let progress = if progress.is_nan() {
            0.0
        } else {
            progress.clamp(0.0, 1.0)
        };
        let (min, max) = self.target.range();
        (self.from + (self.to - self.from) * progress).clamp(min, max)
    }
}
