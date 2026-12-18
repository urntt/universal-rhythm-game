//! The editor's multitrack mix (D216), as VISION's multiple tracks and audio events scope the workspace: clips
//! arranged on tracks, trimmed, looped and faded, with volume and pan per clip, track, group and the whole mix,
//! mute and solo, volume curves, and filters, echo and reverb on clips and tracks ([`crate::effects`]).
//!
//! [`Mix::voices`] says which clips sound at a moment, from where in their source and how loud on each side, so the
//! host only has to read samples and add them up. [`Mix::check`] lists what makes a mix wrong or odd before it is
//! saved. Times are in seconds on the chart's audio timeline; volumes are in decibels.
//!
//! ```
//! use urg_audio::mix::{Clip, Mix, Track};
//!
//! let mut drums = Track::new("drums");
//! drums.clips.push(Clip { at: 2.0, length: 4.0, fade_in: 1.0, ..Clip::new("drums.ogg") });
//! let mix = Mix { tracks: vec![drums], ..Mix::default() };
//!
//! let voices = mix.voices(2.5);
//! assert_eq!(voices[0].source_time, 0.5);
//! // Half way through the fade-in, at half volume, split evenly between the sides.
//! assert!((voices[0].left - 0.5 * std::f64::consts::FRAC_1_SQRT_2).abs() < 1e-9);
//! assert!(mix.voices(6.5).is_empty());
//! ```

use serde::{Deserialize, Serialize};

use crate::effects::{Effect, Invalid};

#[cfg(test)]
mod tests;

/// The quietest volume a clip, track, group or curve point may set, in decibels. At this volume or below, the
/// sound is silent.
pub const SILENT_DB: f64 = -60.0;

/// The loudest volume a clip, track, group or curve point may set, in decibels.
pub const MAX_DB: f64 = 12.0;

/// The shortest loop, in seconds, so a loop can't make the host read the same few samples endlessly.
pub const MIN_LOOP: f64 = 0.01;

/// One point of a clip's volume curve.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Point {
    /// Seconds from the clip's start on the timeline.
    pub at: f64,
    /// The volume change at this point, in decibels.
    pub db: f64,
}

/// A piece of a sound file placed on a track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Clip {
    /// The resource ID of the sound.
    pub source: String,
    /// Where the clip starts on the timeline.
    pub at: f64,
    /// Where in the source it starts playing, so the beginning of the file can be trimmed off.
    pub offset: f64,
    /// How long it plays on the timeline.
    pub length: f64,
    /// When set, the part of the source from `offset` this long repeats until the clip ends.
    pub looped: Option<f64>,
    /// How long the volume rises from silence at the start.
    pub fade_in: f64,
    /// How long the volume falls to silence at the end.
    pub fade_out: f64,
    /// The clip's volume, in decibels.
    pub db: f64,
    /// Left −1 to right 1, added to the track's pan.
    pub pan: f64,
    /// A volume curve on top of `db`, in timeline order. Before the first point and after the last, the nearest
    /// point holds; between points the decibels change in a straight line.
    pub curve: Vec<Point>,
    /// Filters, echo and reverb on this clip alone, in order (D222), before its volume and pan.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
}

impl Clip {
    /// A clip of `source` at the start of the timeline, one second long, at full volume and centred.
    pub fn new(source: impl Into<String>) -> Self {
        Self {
            source: source.into(),
            at: 0.0,
            offset: 0.0,
            length: 1.0,
            looped: None,
            fade_in: 0.0,
            fade_out: 0.0,
            db: 0.0,
            pan: 0.0,
            curve: Vec::new(),
            effects: Vec::new(),
        }
    }

    /// Where the clip ends on the timeline.
    pub fn end(&self) -> f64 {
        self.at + self.length
    }

    /// The time in the source that plays `seconds` into the clip.
    fn source_time(&self, seconds: f64) -> f64 {
        match self.looped {
            Some(period) if period >= MIN_LOOP => self.offset + seconds.rem_euclid(period),
            _ => self.offset + seconds,
        }
    }

    /// The clip's own amplitude `seconds` into it: fades, volume and curve.
    fn amplitude(&self, seconds: f64) -> f64 {
        let mut fade = 1.0_f64;
        if self.fade_in > 0.0 {
            fade = fade.min(seconds / self.fade_in);
        }
        if self.fade_out > 0.0 {
            fade = fade.min((self.length - seconds) / self.fade_out);
        }
        fade.clamp(0.0, 1.0) * amplitude(self.db + curve_db(&self.curve, seconds))
    }
}

impl Default for Clip {
    fn default() -> Self {
        Self::new("")
    }
}

/// A row of clips, mixed together.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Track {
    /// What the charter calls it, such as "vocals".
    pub name: String,
    /// Its clips.
    pub clips: Vec<Clip>,
    /// The track's volume, in decibels.
    pub db: f64,
    /// Left −1 to right 1.
    pub pan: f64,
    /// Silent, whatever solo says.
    pub muted: bool,
    /// While any track or group is soloed, only soloed ones play.
    pub solo: bool,
    /// The name of the group it belongs to, if any.
    pub group: Option<String>,
    /// Filters, echo and reverb on the track's clips mixed together, in order (D222), before the track's volume and
    /// pan.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Effect>,
}

impl Track {
    /// An empty track called `name`, at full volume, centred, in no group.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            clips: Vec::new(),
            db: 0.0,
            pan: 0.0,
            muted: false,
            solo: false,
            group: None,
            effects: Vec::new(),
        }
    }
}

impl Default for Track {
    fn default() -> Self {
        Self::new("")
    }
}

/// Tracks controlled together, such as every drum track.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    /// Its name, which tracks refer to.
    pub name: String,
    /// The group's volume, in decibels, added to each of its tracks.
    pub db: f64,
    /// Silences every track in the group.
    pub muted: bool,
    /// Solos every track in the group.
    pub solo: bool,
}

/// The whole arrangement.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Mix {
    /// The tracks, top to bottom.
    pub tracks: Vec<Track>,
    /// The groups.
    pub groups: Vec<Group>,
    /// The volume of the whole mix, in decibels.
    pub db: f64,
}

/// One clip sounding at a moment.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Voice<'a> {
    /// The track's position in [`Mix::tracks`].
    pub track: usize,
    /// The clip's position in that track's clips.
    pub clip: usize,
    /// The resource ID to read from.
    pub source: &'a str,
    /// Where in the source to read, in seconds.
    pub source_time: f64,
    /// How much of it goes to the left side, 0 for silent and 1 for unchanged.
    pub left: f64,
    /// How much of it goes to the right side.
    pub right: f64,
}

/// Something wrong or odd in a mix.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum Problem {
    /// A number is not finite, or a length, offset, fade or loop is negative.
    #[error("track {track}, clip {clip}: {field} must be {}", if *.negative { "zero or more" } else { "a number" })]
    Number {
        /// The track.
        track: usize,
        /// The clip.
        clip: usize,
        /// The field, as it is spelled in JSON.
        field: &'static str,
        /// Whether the value is negative where it may not be, rather than not a number.
        negative: bool,
    },
    /// A volume is outside [`SILENT_DB`] to [`MAX_DB`], or a pan outside −1 to 1.
    #[error("{place}: {field} is out of range")]
    Range {
        /// Where, such as "track 2" or "the mix".
        place: String,
        /// The field.
        field: &'static str,
    },
    /// The fades together are longer than the clip.
    #[error("track {track}, clip {clip}: the fades are longer than the clip")]
    Fades {
        /// The track.
        track: usize,
        /// The clip.
        clip: usize,
    },
    /// A loop is shorter than [`MIN_LOOP`].
    #[error("track {track}, clip {clip}: the loop is shorter than {MIN_LOOP} seconds")]
    Loop {
        /// The track.
        track: usize,
        /// The clip.
        clip: usize,
    },
    /// The volume curve's points are out of order.
    #[error("track {track}, clip {clip}: the volume curve is not in time order")]
    Curve {
        /// The track.
        track: usize,
        /// The clip.
        clip: usize,
    },
    /// Two clips on one track overlap. They still play together; this is only a warning.
    #[error("track {track}: clips {first} and {second} overlap")]
    Overlap {
        /// The track.
        track: usize,
        /// The earlier clip.
        first: usize,
        /// The later clip.
        second: usize,
    },
    /// A track names a group that doesn't exist, so it plays as if in no group.
    #[error("track {track}: there is no group called {group}")]
    UnknownGroup {
        /// The track.
        track: usize,
        /// The group it names.
        group: String,
    },
    /// Two groups share a name, so tracks use the first.
    #[error("there are two groups called {0}")]
    DuplicateGroup(String),
    /// An effect setting is out of range.
    #[error("{place}: {error}")]
    Effect {
        /// Where, such as "track 2" or "track 2, clip 0".
        place: String,
        /// Which setting.
        error: Invalid,
    },
}

impl Mix {
    /// Where the last clip ends, or 0 with no clips.
    pub fn end(&self) -> f64 {
        self.tracks
            .iter()
            .flat_map(|track| &track.clips)
            .map(Clip::end)
            .fold(0.0, f64::max)
    }

    fn group(&self, name: Option<&str>) -> Option<&Group> {
        name.and_then(|name| self.groups.iter().find(|group| group.name == name))
    }

    /// Whether `track` is heard: not muted by itself or its group, and soloed if anything is.
    pub fn is_audible(&self, track: usize) -> bool {
        let Some(row) = self.tracks.get(track) else {
            return false;
        };
        let group = self.group(row.group.as_deref());
        if row.muted || group.is_some_and(|group| group.muted) {
            return false;
        }
        let soloing = self.tracks.iter().any(|track| track.solo) || self.groups.iter().any(|group| group.solo);
        !soloing || row.solo || group.is_some_and(|group| group.solo)
    }

    /// The clips sounding at `seconds`, in track and clip order, skipping silent ones.
    ///
    /// A clip sounds from its start up to, but not including, its end. Volumes add up in decibels from the clip,
    /// its curve, the track, the group and the mix; pans add up from the clip and the track and are clamped. Pan
    /// uses the equal-power law, so a centred sound is about 3 dB quieter on each side than one panned fully.
    pub fn voices(&self, seconds: f64) -> Vec<Voice<'_>> {
        let mut voices = Vec::new();
        for (index, track) in self.tracks.iter().enumerate() {
            if !self.is_audible(index) {
                continue;
            }
            let group_db = self.group(track.group.as_deref()).map_or(0.0, |group| group.db);
            let shared = amplitude(track.db + group_db + self.db);
            for (clip_index, clip) in track.clips.iter().enumerate() {
                let into = seconds - clip.at;
                if !(into >= 0.0 && into < clip.length) {
                    continue;
                }
                let gain = clip.amplitude(into) * shared;
                if gain.is_nan() || gain <= 0.0 {
                    continue;
                }
                let (left, right) = pan_law((clip.pan + track.pan).clamp(-1.0, 1.0));
                voices.push(Voice {
                    track: index,
                    clip: clip_index,
                    source: &clip.source,
                    source_time: clip.source_time(into),
                    left: gain * left,
                    right: gain * right,
                });
            }
        }
        voices
    }

    /// Lists what is wrong or odd, in track and clip order, then the groups.
    pub fn check(&self) -> Vec<Problem> {
        let mut problems = Vec::new();
        range(&mut problems, "the mix", "db", self.db, SILENT_DB, MAX_DB);
        for (index, track) in self.tracks.iter().enumerate() {
            let place = format!("track {index}");
            range(&mut problems, &place, "db", track.db, SILENT_DB, MAX_DB);
            range(&mut problems, &place, "pan", track.pan, -1.0, 1.0);
            effects(&mut problems, &place, &track.effects);
            if let Some(group) = &track.group
                && self.group(Some(group)).is_none()
            {
                problems.push(Problem::UnknownGroup {
                    track: index,
                    group: group.clone(),
                });
            }
            for (clip_index, clip) in track.clips.iter().enumerate() {
                check_clip(&mut problems, index, clip_index, clip);
            }
            let mut order: Vec<usize> = (0..track.clips.len()).collect();
            order.sort_by(|&a, &b| track.clips[a].at.total_cmp(&track.clips[b].at));
            for pair in order.windows(2) {
                let (first, second) = (&track.clips[pair[0]], &track.clips[pair[1]]);
                if second.at < first.end() {
                    problems.push(Problem::Overlap {
                        track: index,
                        first: pair[0],
                        second: pair[1],
                    });
                }
            }
        }
        for (index, group) in self.groups.iter().enumerate() {
            range(
                &mut problems,
                &format!("group {}", group.name),
                "db",
                group.db,
                SILENT_DB,
                MAX_DB,
            );
            if self.groups[..index].iter().any(|other| other.name == group.name) {
                problems.push(Problem::DuplicateGroup(group.name.clone()));
            }
        }
        problems
    }
}

fn check_clip(problems: &mut Vec<Problem>, track: usize, index: usize, clip: &Clip) {
    let numbers = [
        ("at", clip.at, false),
        ("offset", clip.offset, true),
        ("length", clip.length, true),
        ("fade_in", clip.fade_in, true),
        ("fade_out", clip.fade_out, true),
        ("db", clip.db, false),
        ("pan", clip.pan, false),
    ];
    let mut finite = true;
    for (field, value, non_negative) in numbers
        .into_iter()
        .chain(clip.looped.map(|period| ("looped", period, true)))
    {
        if !value.is_finite() || (non_negative && value < 0.0) {
            finite = false;
            problems.push(Problem::Number {
                track,
                clip: index,
                field,
                negative: value.is_finite(),
            });
        }
    }
    if clip
        .curve
        .iter()
        .any(|point| !point.at.is_finite() || !point.db.is_finite())
    {
        finite = false;
        problems.push(Problem::Number {
            track,
            clip: index,
            field: "curve",
            negative: false,
        });
    }
    if !finite {
        return;
    }
    let place = format!("track {track}, clip {index}");
    range(problems, &place, "db", clip.db, SILENT_DB, MAX_DB);
    range(problems, &place, "pan", clip.pan, -1.0, 1.0);
    if clip.curve.iter().any(|point| !(SILENT_DB..=MAX_DB).contains(&point.db)) {
        problems.push(Problem::Range {
            place: place.clone(),
            field: "curve",
        });
    }
    effects(problems, &place, &clip.effects);
    if clip.fade_in + clip.fade_out > clip.length {
        problems.push(Problem::Fades { track, clip: index });
    }
    if clip.looped.is_some_and(|period| period < MIN_LOOP) {
        problems.push(Problem::Loop { track, clip: index });
    }
    if clip.curve.windows(2).any(|pair| pair[1].at < pair[0].at) {
        problems.push(Problem::Curve { track, clip: index });
    }
}

fn effects(problems: &mut Vec<Problem>, place: &str, effects: &[Effect]) {
    for effect in effects {
        if let Err(error) = effect.check() {
            problems.push(Problem::Effect {
                place: place.to_owned(),
                error,
            });
        }
    }
}

fn range(problems: &mut Vec<Problem>, place: &str, field: &'static str, value: f64, low: f64, high: f64) {
    if !(low..=high).contains(&value) {
        problems.push(Problem::Range {
            place: place.to_owned(),
            field,
        });
    }
}

/// The amplitude of a volume in decibels, 0 at or below [`SILENT_DB`] and for anything that isn't a number.
pub fn amplitude(db: f64) -> f64 {
    if db > SILENT_DB {
        10_f64.powf(db.min(MAX_DB * 4.0) / 20.0)
    } else {
        0.0
    }
}

/// The left and right gains of a pan from −1 to 1, by the equal-power law. A pan that isn't a number is taken as
/// the centre, as [`amplitude`] takes such a volume as silence, so that one bad setting can't turn the whole mix
/// into noise that isn't a number.
pub fn pan_law(pan: f64) -> (f64, f64) {
    let pan = if pan.is_nan() { 0.0 } else { pan.clamp(-1.0, 1.0) };
    let angle = (pan + 1.0) * std::f64::consts::FRAC_PI_4;
    (angle.cos(), angle.sin())
}

/// The curve's decibels `seconds` into the clip.
fn curve_db(curve: &[Point], seconds: f64) -> f64 {
    let Some(first) = curve.first() else { return 0.0 };
    if seconds <= first.at {
        return first.db;
    }
    for pair in curve.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if seconds < b.at {
            let span = b.at - a.at;
            return if span > 0.0 {
                a.db + (b.db - a.db) * (seconds - a.at) / span
            } else {
                b.db
            };
        }
    }
    curve.last().map_or(0.0, |last| last.db)
}
