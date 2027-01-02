//! What a ring chart draws at a moment of the song (D297).
//!
//! [`RingScene`] follows how MajdataPlay draws ring notes (checked against `TapDrop.cs`, `HoldDrop.cs`,
//! `TouchDrop.cs`, `TouchHoldDrop.cs`, `SlideBase.cs`, `SingleSlideBase.cs` and `NoteLoader.cs` of
//! `LingFeng-bbben/MajdataPlay`, GPL-3.0; only the behavior is followed, no code is used). Distances are given with
//! the judgment ring as radius 1; MajdataPlay's ring has radius 4.8 and its notes start at 1.225 from the center.
//!
//! - A Tap, a Hold or a slide's head starts to show when it is [`RingSettings::appear_rate`] grown: it grows at
//!   [`INNER_RADIUS`] until it reaches full size, then moves out along its key at the note speed and reaches the
//!   ring at its time. The note speed is MajdataPlay's speed for the player's tap speed, times the `<HS*x>` change in
//!   effect at the note's beat ([`SpeedTarget::Notes`]). Its guide circle shows once it is more than 0.3 grown.
//! - A Hold's head stops at the ring and its tail follows from [`INNER_RADIUS`] at the same speed, so the body
//!   shrinks into the ring until the Hold ends.
//! - A Touch or a Touch Hold fades in over the first fifth of the touch time for the player's touch speed, then
//!   its four pieces close in on the area and meet at its time. A Touch Hold then fills its border over its length.
//! - A slide's path fades in to half opacity from 3.926913 ÷ note speed seconds before its head, and to full opacity
//!   0.05 seconds before. Its star fades in and grows at the start of the path while the slide waits, then moves
//!   along the path by length while the slide moves. A slide without a head draws no star; one without a fade-in
//!   shows its whole path at once when it would start to fade in. Each path of a slide has its own star. The arrows
//!   behind the star are hidden; [`RingScene::judged_frame`] hides them instead as far as the player has passed the
//!   path's areas, as MajdataPlay does while a slide is played (D310).
//! - A Tap, a Touch or a slide's head that was hit or missed is not drawn. A Hold or a Touch Hold is drawn until it
//!   ends, at half its opacity when it was missed. A slide's path and star are drawn until the path's movement ends.
//! - Notes are listed in the order they are drawn: slide paths, then Holds, Taps and heads, then slide stars, then
//!   Touch Holds and Touches. Within a layer, a later note is drawn below an earlier one, so it comes first.
//!
//! - Notes on one beat are joined by each-lines ([`RingFrame::each_lines`], D811): the Taps, Holds and slide heads
//!   of a beat, mines left out, in chart order, each with the next one on another key, by an arc of the ring from
//!   one key to the other the short way (from the later key when they are opposite). The arc is at the distance of
//!   the notes from the center and shows while both are drawn more than 0.3 grown and neither has been played.
//! - When more Touches wait in one area than the one in front, the front one shows how many follow
//!   ([`RingFrame::touch_stacks`], D812), as MajdataPlay's touch borders do: the second and third Touch or Touch Hold
//!   shown in the area, with their break and EACH marks, from when they start to show until they are played.
//!
//! `<SV*x>` changes ([`SpeedTarget::Slides`]) are not drawn, as in MajdataPlay. Slide paths come from
//! [`slide_path`], so loops and fans are only roughly the shape the player sees.

use std::collections::{HashMap, HashSet};

use urg_core::Rational;
use urg_playback::Timeline;
use urg_urc::Chart;
use urg_urc::ObjectId;
use urg_urc::geometry::{Path, Point, key_angle, key_position, slide_path, slide_path_with_sections};
use urg_urc::ring::{
    Key, NoteModifiers, RingNoteKind, RingPlayfield, SlideDuration, SlideHead, SlideShape, SlideTrack, SpeedTarget,
    TapStyle, TouchArea, TouchGroup,
};

use crate::{Played, Visuals};

/// MajdataPlay's judgment ring radius, in its own units.
const RING: f64 = 4.8;
/// Where notes start, in MajdataPlay's units.
const START: f64 = 1.225;
/// Where notes start, with the judgment ring as radius 1.
pub const INNER_RADIUS: f64 = START / RING;
/// How far a Touch's pieces start from its center, in MajdataPlay's units.
const FAN_START: f64 = 0.30;
/// How fast a slide head with a rotating star (Simai `$$`) turns, in degrees per second clockwise.
const FAKE_SPIN: f64 = 440.0;

/// Live changes to a preview's appearance. Unset or invalid fields keep the scene's values.
/// Moving the arrows in time never retimes the guide stars or changes a note's judgment.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct RingMotion {
    /// Growth per unit of travel before a head leaves the center. Must be positive and finite.
    pub appear_rate: Option<f64>,
    /// Seconds to delay the first visible path arrows. Negative values show them earlier.
    pub slide_fade_in_offset: Option<f64>,
    /// Whether star-shaped heads spin during their approach.
    pub is_star_rotation: Option<bool>,
}

/// The player's settings that change how ring notes move.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RingSettings {
    /// The tap speed, as MajdataPlay's setting: 7.5 by default. A negative speed sends notes the other way.
    pub tap_speed: f64,
    /// The touch speed, as MajdataPlay's setting: 7.5 by default.
    pub touch_speed: f64,
    /// How much a note has grown for each unit it moves while it grows at the center: 0.265 by default.
    pub appear_rate: f64,
    /// How many seconds later slide paths start to fade in: 0 by default.
    pub slide_fade_in_offset: f64,
    /// Whether slide heads turn as they approach: on by default.
    pub is_star_rotation: bool,
}

impl Default for RingSettings {
    fn default() -> Self {
        Self {
            tap_speed: 7.5,
            touch_speed: 7.5,
            appear_rate: 0.265,
            slide_fade_in_offset: 0.0,
            is_star_rotation: true,
        }
    }
}

impl RingSettings {
    /// Whether every setting can be drawn with (D343): the speeds and the fade-in offset are finite numbers, and
    /// the touch speed and the appear rate are above zero. A touch speed of zero would never bring a Touch in, and a
    /// note that grows by nothing never reaches its size.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        self.tap_speed.is_finite()
            && self.slide_fade_in_offset.is_finite()
            && [self.touch_speed, self.appear_rate]
                .iter()
                .all(|value| value.is_finite() && *value > 0.0)
    }

    /// These settings with each one that is not valid, as [`RingSettings::is_valid`] says, at its default.
    #[must_use]
    pub fn or_defaults(self) -> Self {
        let defaults = Self::default();
        let positive = |value: f64, default: f64| {
            if value.is_finite() && value > 0.0 {
                value
            } else {
                default
            }
        };
        let finite = |value: f64, default: f64| if value.is_finite() { value } else { default };
        Self {
            tap_speed: finite(self.tap_speed, defaults.tap_speed),
            touch_speed: positive(self.touch_speed, defaults.touch_speed),
            appear_rate: positive(self.appear_rate, defaults.appear_rate),
            slide_fade_in_offset: finite(self.slide_fade_in_offset, defaults.slide_fade_in_offset),
            is_star_rotation: self.is_star_rotation,
        }
    }

    /// How many of MajdataPlay's units a note moves each second at the player's tap speed, before `<HS*x>` changes.
    #[must_use]
    pub fn note_speed(&self) -> f64 {
        let speed = 107.25 / (71.418_449_1 * (self.tap_speed.abs() + 0.9975).powf(-0.985_558_604));
        speed.copysign(self.tap_speed)
    }
}

/// How many real seconds the firework of a Touch lasts, as MajdataPlay's firework animation (D795).
pub const FIREWORK_DURATION: f64 = 1.5;

/// A firework set off by a Touch or Touch Hold that has one (D795).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnFirework {
    /// The Touch's ID.
    pub id: ObjectId,
    /// Where it bursts: the center of the Touch's area, in the units of [`touch_center`].
    pub point: Point,
    /// How far through its life it is, from 0 as it is set off to just below 1.
    pub progress: f64,
}

/// The notes of a ring chart, ready to say what is drawn at each moment.
#[derive(Debug, Clone)]
pub struct RingScene {
    settings: RingSettings,
    visuals: Visuals,
    notes: Vec<SceneNote>,
    paths: HashMap<(ObjectId, usize), usize>,
    double_stars: HashSet<ObjectId>,
    /// The notes that each-lines join, by their place in `notes`, with the key each arc starts from and how many
    /// keys clockwise it spans (D811).
    pairs: Vec<EachPair>,
}

#[derive(Debug, Clone, Copy)]
struct EachPair {
    notes: [usize; 2],
    from: Key,
    keys: u8,
}

#[derive(Debug, Clone)]
struct SceneNote {
    id: ObjectId,
    modifiers: NoteModifiers,
    is_each: bool,
    time: f64,
    shape: SceneShape,
}

#[derive(Debug, Clone)]
enum SceneShape {
    Tap {
        key: Key,
        style: TapStyle,
        speed: f64,
        /// Degrees per second clockwise.
        spin: f64,
        is_head: bool,
    },
    Hold {
        key: Key,
        speed: f64,
        end: f64,
    },
    Touch {
        area: TouchArea,
        speed: f64,
        /// The absolute end of a Touch Hold in song seconds.
        end: Option<f64>,
        /// Whether a firework plays when it is hit, or when a Touch Hold ends.
        firework: bool,
    },
    Path {
        track: usize,
        path: Path,
        sections: Box<[SlideSection]>,
        timing: PathTiming,
        modifiers: NoteModifiers,
        is_each: bool,
        speed: f64,
        has_star: bool,
        fades_in: bool,
        /// For a fan, the lines from the start key to the neighbors of the end key that its two outer stars follow:
        /// counterclockwise, then clockwise.
        fan: Option<[Path; 2]>,
    },
}

/// One authored segment of a connected Slide, indexed in its original polyline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SlideSection {
    /// Last point, shared with the following section. The first section starts at point zero.
    pub end: usize,
    /// Length in judgment radii, before any timing is applied.
    pub length: f64,
    /// This section ends where two consecutive arcs on the judgment circle meet.
    pub arc_joint: bool,
}

fn connected_path(start: Key, track: &SlideTrack) -> (Path, Box<[SlideSection]>) {
    let segments = &track.segments;
    if segments.len() <= 1 {
        return (slide_path(start, segments), Box::default());
    }
    let mut end = 0;
    let mut sections = Vec::with_capacity(segments.len());
    let path = slide_path_with_sections(start, segments, |points| {
        end += points.len() - 1;
        let length = points
            .windows(2)
            .map(|p| (p[0].x - p[1].x).hypot(p[0].y - p[1].y))
            .sum();
        let index = sections.len();
        let arc_joint = segments
            .get(index + 1)
            .is_some_and(|next| on_rim(&segments[index].shape, false) && on_rim(&next.shape, true));
        sections.push(SlideSection { end, length, arc_joint });
    });
    (path, sections.into_boxed_slice())
}

fn on_rim(shape: &SlideShape, first: bool) -> bool {
    use urg_urc::ring::PathStep;
    match shape {
        SlideShape::Arc { .. } => true,
        SlideShape::Code { steps } => {
            let edge = if first { steps.first() } else { steps.last() };
            matches!(edge, Some(PathStep::Turn { circle: 9, .. }))
        }
        _ => false,
    }
}

/// Keep the same absolute section boundaries as the simulated finger. Normalizing a song time
/// before choosing the section can put an instantaneous jump on the wrong side of a joint.
#[derive(Debug, Clone)]
struct PathTiming {
    start: f64,
    end: f64,
    /// Section ends in song seconds and fractions of the whole path length.
    joints: Vec<(f64, f64)>,
}

impl PathTiming {
    fn new(timeline: &Timeline, head: Rational, key: Key, track: &SlideTrack) -> Self {
        let (start, end) = timeline.slide_times(head, track);
        let mut joints = Vec::new();
        if matches!(track.duration, SlideDuration::PerSegment(_)) && track.segments.len() > 1 && end > start {
            let mut distance = 0.0;
            for (until, path) in timeline.slide_paths(key, &track.segments, track, head) {
                distance += path.length();
                joints.push((until, distance));
            }
            if distance > 0.0 {
                for (_, length) in &mut joints {
                    *length /= distance;
                }
            } else {
                joints.clear();
            }
        }
        Self { start, end, joints }
    }

    fn progress(&self, at: f64) -> Option<f64> {
        if at < self.start {
            return Some(0.0);
        }
        if at >= self.end {
            return None;
        }
        let next = self.joints.partition_point(|&(until, _)| until <= at);
        let (start, from) = next.checked_sub(1).map_or((self.start, 0.0), |i| self.joints[i]);
        let (end, to) = self.joints.get(next).copied().unwrap_or((self.end, 1.0));
        Some(from + (to - from) * ((at - start) / (end - start)))
    }
}

/// What is drawn at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct RingFrame {
    /// The notes, in the order they are drawn.
    pub notes: Vec<DrawnRingNote>,
    /// The arcs that join notes on one beat (D811), drawn under the notes.
    pub each_lines: Vec<DrawnEachLine>,
    /// The areas where more than one Touch is shown (D812).
    pub touch_stacks: Vec<DrawnTouchStack>,
}

/// An area where more Touches wait behind the one in front (D812), as MajdataPlay marks them with its touch borders.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnTouchStack {
    /// The area's center, as [`DrawnRingNote::x`] gives it.
    pub x: f64,
    /// See [`DrawnTouchStack::x`].
    pub y: f64,
    /// The break, EX and mine marks and whether it is an EACH, of the second and the third Touch, in time order.
    pub behind: Vec<(NoteModifiers, bool)>,
    /// The front Touch's opacity.
    pub opacity: f64,
}

/// An arc of the ring that joins two notes on one beat, as MajdataPlay draws its each-lines (D811).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DrawnEachLine {
    /// Where it starts, in degrees clockwise from the top: the angle of the key it starts from.
    pub from: f64,
    /// How far it reaches clockwise, in degrees: 45 for each key it spans, from 45 to 180.
    pub span: f64,
    /// Its distance from the center, with the judgment ring as radius 1.
    pub radius: f64,
    /// The number of Hold heads at the ends of the arc. The other endpoints are Tap heads,
    /// including stars. Hosts can hide the arc with either endpoint.
    pub hold_count: u8,
    /// Its opacity from 0 to 1, the lower of its two notes'.
    pub opacity: f64,
}

/// A ring note, or one part of a slide, as it is drawn.
#[derive(Debug, Clone, PartialEq)]
pub struct DrawnRingNote {
    /// The note's ID.
    pub id: ObjectId,
    /// What is drawn.
    pub part: RingPart,
    /// Where its center is, with the judgment ring as radius 1, `x` to the right and `y` upwards. For a Hold, the
    /// center of its head; for a slide's path, its start.
    pub x: f64,
    /// See [`DrawnRingNote::x`].
    pub y: f64,
    /// How far its image is turned, in degrees clockwise from upright. A Tap, a Hold or a head faces out along its
    /// key, a Touch faces the center, and a slide's star faces the way it moves.
    pub rotation: f64,
    /// Its size, 1 at full size.
    pub scale: f64,
    /// Its opacity from 0 to 1.
    pub opacity: f64,
    /// Whether it is on the same beat as another note of its kind, which MajdataPlay colors as a pair.
    pub is_each: bool,
    /// Its break, EX and mine flags: for a slide's path and star, those of the path.
    pub modifiers: NoteModifiers,
}

/// What kind of thing is drawn, and what only that kind has.
#[derive(Debug, Clone, PartialEq)]
pub enum RingPart {
    /// A Tap, or a slide's head.
    Tap {
        /// The key.
        key: Key,
        /// Whether it is a round tap or a star. A slide's head with a star is [`TapStyle::Star`].
        style: TapStyle,
        /// Whether it is a slide's head.
        is_head: bool,
        /// The radius of its guide circle while it shows.
        guide: Option<f64>,
    },
    /// A Hold.
    Hold {
        /// The key.
        key: Key,
        /// Current play state, so a skin can change between idle, held and released sprites.
        played: Played,
        /// Where the center of its tail is.
        tail_x: f64,
        /// See [`RingPart::Hold::tail_x`].
        tail_y: f64,
        /// Whether its tail cap shows: only once the tail has left [`INNER_RADIUS`].
        has_tail: bool,
        /// The radius of its guide circle while it shows.
        guide: Option<f64>,
    },
    /// A Touch or a Touch Hold.
    Touch {
        /// The area.
        area: TouchArea,
        /// How far its four pieces are from the area, from 1 when they appear to 0 when they meet at its time.
        spread: f64,
        /// Whether its border shows: from its time on.
        has_border: bool,
        /// Touch Holds keep their identity during approach with zero progress. Draw the fill only from arrival.
        hold: Option<f64>,
        /// Whether a firework plays when it is hit, or when a Touch Hold ends (D795), so it can be told apart before.
        firework: bool,
    },
    /// A slide's path, with its arrows.
    SlidePath {
        /// The path's place in the slide's tracks.
        track: usize,
        /// How far along the path its star is, from 0 to 1.
        progress: f64,
        /// How far along the path the arrows are hidden, from 0 to 1: how far the player has passed along it when
        /// the frame says so ([`RingScene::judged_frame`], D310), otherwise as far as the star.
        passed: f64,
    },
    /// A slide's star.
    SlideStar {
        /// The path's place in the slide's tracks.
        track: usize,
        /// For one of the two outer stars of a fan (Simai `w`), which neighbor of the end key it goes to; `None` for
        /// the star of any other path and for the middle star of a fan.
        fan: Option<FanStar>,
    },
}

/// Which of the two outer stars of a fan a [`RingPart::SlideStar`] is.
///
/// As in MajdataPlay, a fan has three stars that move in straight lines from the start key to the end key and to its
/// two neighbors, each turned along its own line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FanStar {
    /// The star that goes to the key counterclockwise from the end key.
    Counterclockwise,
    /// The star that goes to the key clockwise from the end key.
    Clockwise,
}

impl RingScene {
    /// The scene of the ring notes of `chart` for the player's `settings`, or `None` when it has none. A setting that
    /// is not valid ([`RingSettings::is_valid`]) is taken at its default.
    #[must_use]
    pub fn new(chart: &Chart, settings: RingSettings) -> Option<Self> {
        let settings = settings.or_defaults();
        let playfield = chart.ring.as_ref()?;
        let timeline = Timeline::from_timing(&chart.timing);
        let tempo = &chart.timing.tempo;
        let note_speed = settings.note_speed();
        // Count paths rather than notes. Simai can put several tracks on one slide, or
        // give a second track a hidden head at the same key and beat (MajdataPlay dev).
        let mut starts = HashMap::new();
        for note in &playfield.notes {
            if let RingNoteKind::Slide { key, tracks, .. } = &note.kind {
                let count = tracks.iter().filter(|track| !track.modifiers.is_mine).count();
                *starts.entry((note.beat, *key)).or_insert(0) += count;
            }
        }
        let mut double_stars = HashSet::new();
        let mut notes = Vec::new();
        for note in &playfield.notes {
            let time = timeline.seconds_at(note.beat);
            let multiplier = speed_multiplier(playfield, note.beat);
            let speed = note_speed * multiplier;
            let touch_speed = settings.touch_speed.abs() * multiplier.abs();
            let seconds = |end: Option<Rational>| end.map_or(time, |end| timeline.seconds_at(end)).max(time);
            let mut push = |shape| {
                notes.push(SceneNote {
                    id: note.id,
                    modifiers: note.modifiers,
                    is_each: false,
                    time,
                    shape,
                });
            };
            match &note.kind {
                RingNoteKind::Tap { key, style } => push(SceneShape::Tap {
                    key: *key,
                    style: *style,
                    speed,
                    spin: if *style == TapStyle::RotatingStar {
                        FAKE_SPIN
                    } else {
                        0.0
                    },
                    is_head: false,
                }),
                RingNoteKind::Hold { key, duration } => push(SceneShape::Hold {
                    key: *key,
                    speed: speed.abs(),
                    end: seconds(duration.end_beat(note.beat, tempo).ok()),
                }),
                RingNoteKind::Touch { area, firework } => push(SceneShape::Touch {
                    area: *area,
                    speed: touch_speed,
                    end: None,
                    firework: *firework,
                }),
                RingNoteKind::TouchHold {
                    area,
                    duration,
                    firework,
                } => push(SceneShape::Touch {
                    area: *area,
                    speed: touch_speed,
                    end: Some(seconds(duration.end_beat(note.beat, tempo).ok())),
                    firework: *firework,
                }),
                RingNoteKind::Slide { key, head, tracks } => {
                    if *head == SlideHead::Star && starts.get(&(note.beat, *key)).is_some_and(|&n| n > 1) {
                        double_stars.insert(note.id);
                    }
                    let mut paths = tracks
                        .iter()
                        .map(|track| (track, PathTiming::new(&timeline, note.beat, *key, track)))
                        .peekable();
                    let (has_star, fades_in) = match head {
                        SlideHead::Star | SlideHead::Tap => (true, true),
                        SlideHead::Hidden { fade_in } => (false, *fade_in),
                    };
                    if has_star {
                        let style = if *head == SlideHead::Tap {
                            TapStyle::Ring
                        } else {
                            TapStyle::Star
                        };
                        let spin = match paths.peek() {
                            Some((_, timing)) if timing.end > timing.start => 180.0 / (timing.end - timing.start),
                            _ => 0.0,
                        };
                        push(SceneShape::Tap {
                            key: *key,
                            style,
                            speed,
                            spin: if style == TapStyle::Star { spin } else { 0.0 },
                            is_head: true,
                        });
                    }
                    for (index, (track, timing)) in paths.enumerate() {
                        let fan = match track.segments.as_slice() {
                            [segment] if segment.shape == SlideShape::Fan => Some([-1, 1].map(|side| Path {
                                points: vec![key_position(*key), key_position(segment.end.rotate(side))],
                                approximate: false,
                            })),
                            _ => None,
                        };
                        let (path, sections) = connected_path(*key, track);
                        push(SceneShape::Path {
                            track: index,
                            path,
                            sections,
                            timing,
                            modifiers: track.modifiers,
                            is_each: false,
                            speed: speed.abs(),
                            has_star,
                            fades_in,
                            fan,
                        });
                    }
                }
                RingNoteKind::Raw { .. } => {}
            }
        }
        // URC asks for notes sorted by beat but a chart need not be; eaches are found among neighbours, so the scene
        // is put in time order first. The sort is stable, so notes at one time keep the chart's order (D352).
        notes.sort_by(|a, b| a.time.total_cmp(&b.time));
        mark_eaches(&mut notes);
        let pairs = each_pairs(&notes);
        let mut paths = HashMap::new();
        for (index, note) in notes.iter().enumerate() {
            if let SceneShape::Path { track, .. } = note.shape {
                paths.entry((note.id, track)).or_insert(index);
            }
        }
        Some(Self {
            settings,
            visuals: Visuals::default(),
            notes,
            paths,
            double_stars,
            pairs,
        })
    }

    /// The same scene, drawn with the visual mods `visuals` (D312): Taps, Holds, slide heads and Touches are veiled
    /// along their approach, from when they start to show to their time, and every note and star but the slide
    /// tracks is drawn at the note size; slide tracks are left out when the mods hide them.
    #[must_use]
    pub fn with_visuals(mut self, visuals: Visuals) -> Self {
        self.visuals = visuals;
        self
    }

    /// The visual mods the scene is drawn with.
    #[must_use]
    pub fn visuals(&self) -> &Visuals {
        &self.visuals
    }

    /// The player's settings the scene was made for.
    #[must_use]
    pub fn settings(&self) -> RingSettings {
        self.settings
    }

    /// Whether this visible star head starts two or more non-mine paths from the same key.
    /// A single fan is one path, and its moving stars never use a double head.
    #[must_use]
    pub fn is_double_star(&self, id: ObjectId) -> bool {
        self.double_stars.contains(&id)
    }

    /// Include notes on an accompanying playfield in the simultaneous head highlight (D855).
    /// Their onsets are in song seconds. They have no ring key to connect with an arc, and
    /// don't take part in slide path groups.
    #[must_use]
    pub fn with_other_heads(mut self, onsets: impl Iterator<Item = f64>) -> Self {
        let mut times: Vec<_> = onsets.collect();
        times.sort_by(f64::total_cmp);
        for note in &mut self.notes {
            if !note.modifiers.is_mine
                && !matches!(note.shape, SceneShape::Path { .. })
                && times.binary_search_by(|time| time.total_cmp(&note.time)).is_ok()
            {
                note.is_each = true;
            }
        }
        self
    }

    /// The notes whose Tap, Hold, slide head, Touch or Touch Hold shares its beat with another such part
    /// ([`DrawnRingNote::is_each`]). A player that draws the chart as judgment lines can mark the same notes (D806).
    #[must_use]
    pub fn eaches(&self) -> std::collections::HashSet<ObjectId> {
        self.notes
            .iter()
            .filter(|note| note.is_each && !matches!(note.shape, SceneShape::Path { .. }))
            .map(|note| note.id)
            .collect()
    }

    /// Slide paths have their own simultaneous groups, independent of the heads sharing their IDs.
    /// Report one entry per track, including tracks with no visible head.
    pub fn path_appearances(&self) -> impl Iterator<Item = (NoteModifiers, bool)> + '_ {
        self.track_appearances().map(|(modifiers, each, _)| (modifiers, each))
    }

    /// As [`Self::path_appearances`], with a final flag for a track drawn as a three-way fan.
    pub fn track_appearances(&self) -> impl Iterator<Item = (NoteModifiers, bool, bool)> + '_ {
        self.notes.iter().filter_map(|note| match &note.shape {
            SceneShape::Path {
                modifiers,
                is_each,
                fan,
                ..
            } => Some((*modifiers, *is_each, fan.is_some())),
            _ => None,
        })
    }

    /// What is drawn at song time `at` while each note has been played as `played` says. For a slide, `played`
    /// says what happened to its head.
    pub fn frame(&self, at: f64, played: impl Fn(ObjectId) -> Played) -> RingFrame {
        self.frame_with(at, None, RingMotion::default(), |note| played(note.id), |_, _| None)
    }

    /// What is drawn at song time `at`, as [`RingScene::frame`] gives it, with the arrows of each slide path hidden
    /// as far as `passed(id, track)` says the player has passed along it, as MajdataPlay hides them while a slide is
    /// played (D310). A path for which it gives `None` hides its arrows as far as its star.
    #[must_use]
    pub fn judged_frame(
        &self,
        at: f64,
        played: impl Fn(ObjectId) -> Played,
        passed: impl Fn(ObjectId, usize) -> Option<f64>,
    ) -> RingFrame {
        self.frame_with(at, None, RingMotion::default(), |note| played(note.id), passed)
    }

    /// What is drawn at song time `at` in auto play: each note is hit at its time, and a Hold held to its end.
    #[must_use]
    pub fn auto_frame(&self, at: f64) -> RingFrame {
        self.preview_frame(at, crate::Preview::default())
    }

    /// Draw a preview with independent note approach speed. A slide star still follows the song clock.
    /// Unplayed Touch notes fade after their onset, without an implied judgment.
    #[must_use]
    pub fn preview_frame(&self, at: f64, settings: crate::Preview) -> RingFrame {
        self.preview_with_motion(at, settings, RingMotion::default())
    }

    /// As [`Self::preview_frame`], with live changes to the appearance of heads and paths.
    /// Changing the preview never rewrites the chart or the scene's original settings.
    #[must_use]
    pub fn preview_with_motion(&self, at: f64, settings: crate::Preview, motion: RingMotion) -> RingFrame {
        self.frame_with(
            at,
            Some(settings),
            motion,
            |note| {
                if !settings.is_auto || note.time > at || (note.modifiers.is_mine && note.end() > at) {
                    Played::Waiting
                } else if note.end() > at {
                    Played::Holding
                } else {
                    Played::Hit
                }
            },
            |_, _| None,
        )
    }

    /// How much faster than this scene's settings a preview moves the Taps, Holds and slides, and the Touches: by
    /// its own tap and touch speeds when it has them (D813), and by its scroll rate otherwise.
    fn scrolls(&self, preview: crate::Preview) -> [f64; 2] {
        let rate = preview.speed();
        let usable = |speed: Option<f64>| speed.filter(|speed| speed.is_finite() && *speed > 0.0);
        let taps = usable(preview.tap_speed).map_or(rate, |tap| {
            let wanted = RingSettings {
                tap_speed: tap,
                ..self.settings
            }
            .note_speed();
            (wanted / self.settings.note_speed()).abs()
        });
        let touches = usable(preview.touch_speed).map_or(rate, |touch| touch / self.settings.touch_speed);
        [taps, touches]
    }

    /// The half-open intervals of Touch Holds pressed by auto play, in song seconds.
    /// Zero-length holds and mines have no sustained contact.
    pub fn auto_touch_holds(&self) -> impl Iterator<Item = [f64; 2]> + '_ {
        self.notes.iter().filter_map(|note| {
            let SceneShape::Touch { end: Some(end), .. } = note.shape else {
                return None;
            };
            (!note.modifiers.is_mine && end > note.time).then_some([note.time, end])
        })
    }

    /// Firework events in chart order. A Touch bursts at its time and a Touch Hold at its end (D795).
    /// A mine sets none off. Sound and picture both use the same settlement, in song seconds.
    pub fn firework_events(&self) -> impl Iterator<Item = (ObjectId, TouchArea, f64)> + '_ {
        self.notes.iter().filter_map(|note| {
            let SceneShape::Touch {
                area,
                end,
                firework: true,
                ..
            } = note.shape
            else {
                return None;
            };
            if note.modifiers.is_mine {
                return None;
            }
            Some((note.id, area, end.unwrap_or(note.time)))
        })
    }

    /// The fireworks shown in auto play at song time `at`. Each lasts [`FIREWORK_DURATION`] real seconds.
    #[must_use]
    pub fn auto_fireworks(&self, at: f64, rate: f64) -> Vec<DrawnFirework> {
        if !(rate.is_finite() && rate > 0.0 && at.is_finite()) {
            return Vec::new();
        }
        let life = FIREWORK_DURATION * rate;
        self.firework_events()
            .filter_map(|(id, area, start)| {
                let progress = (at - start) / life;
                (0.0..1.0).contains(&progress).then(|| DrawnFirework {
                    id,
                    point: touch_center(area),
                    progress,
                })
            })
            .collect()
    }

    /// The lines that slide path `track` of note `id` is drawn along, with the judgment ring as radius 1 (D320):
    /// the path itself, then for a fan the lines to the two neighbors of its end key, counterclockwise first. Empty
    /// when the note has no such path.
    #[must_use]
    pub fn slide_lines(&self, id: ObjectId, track: usize) -> Vec<&Path> {
        self.slide_paths(id, track).collect()
    }

    /// The authored segments of a chained Slide. A standalone shape has no internal joints,
    /// including when its geometry passes through other keys or the circle's center.
    #[must_use]
    pub fn slide_sections(&self, id: ObjectId, track: usize) -> &[SlideSection] {
        if let Some(&index) = self.paths.get(&(id, track))
            && let SceneShape::Path { sections, .. } = &self.notes[index].shape
        {
            return sections;
        }
        &[]
    }

    /// The paths of [`Self::slide_lines`], indexed at scene preparation and borrowed without allocation.
    pub fn slide_paths(&self, id: ObjectId, track: usize) -> impl Iterator<Item = &Path> {
        self.paths
            .get(&(id, track))
            .and_then(|&index| match &self.notes[index].shape {
                SceneShape::Path { path, fan, .. } => Some(std::iter::once(path).chain(fan.iter().flatten())),
                _ => None,
            })
            .into_iter()
            .flatten()
    }

    fn frame_with(
        &self,
        at: f64,
        preview: Option<crate::Preview>,
        motion: RingMotion,
        played: impl Fn(&SceneNote) -> Played,
        passed: impl Fn(ObjectId, usize) -> Option<f64>,
    ) -> RingFrame {
        let scroll = preview.map_or([1.0; 2], |p| self.scrolls(p));
        let fades_unplayed = preview.is_some_and(|p| !p.is_auto);
        let rate = motion
            .appear_rate
            .filter(|value| value.is_finite() && *value > 0.0)
            .unwrap_or(self.settings.appear_rate);
        let fade_offset = motion
            .slide_fade_in_offset
            .filter(|value| value.is_finite())
            .unwrap_or(self.settings.slide_fade_in_offset);
        let rotating = motion.is_star_rotation.unwrap_or(self.settings.is_star_rotation);
        let mut drawn: Vec<(u8, f64, DrawnRingNote)> = Vec::new();
        let visuals = &self.visuals;
        for note in &self.notes {
            let played = played(note);
            let veil = if visuals.veils.is_empty() {
                1.0
            } else {
                let appear = match &note.shape {
                    SceneShape::Tap { speed, .. } | SceneShape::Hold { speed, .. } => {
                        Some(appears(speed * scroll[0], rate))
                    }
                    SceneShape::Touch { speed, .. } => Some(-touch_time(speed * scroll[1])),
                    SceneShape::Path { .. } => None,
                };
                appear.map_or(1.0, |appear| {
                    visuals.opacity(urg_playback::approach(note.time + appear, note.time, at))
                })
            };
            let mut push = |layer, part: RingPart, point: Point, rotation, scale, opacity: f64, modifiers, is_each| {
                let is_track = matches!(part, RingPart::SlidePath { .. });
                if is_track && visuals.hides_slide_tracks {
                    return;
                }
                let (scale, opacity) = if is_track {
                    (scale, opacity)
                } else {
                    (visuals.size(scale), opacity * veil)
                };
                if opacity > 0.0 {
                    drawn.push((
                        layer,
                        note.time,
                        DrawnRingNote {
                            id: note.id,
                            part,
                            x: point.x,
                            y: point.y,
                            rotation,
                            scale,
                            opacity: opacity.min(1.0),
                            is_each,
                            modifiers,
                        },
                    ));
                }
            };
            match &note.shape {
                SceneShape::Tap {
                    key,
                    style,
                    speed,
                    spin,
                    is_head,
                } => {
                    if matches!(played, Played::Hit | Played::Missed | Played::Holding) {
                        continue;
                    }
                    let Some(approach) = approach(at - note.time, speed * scroll[0], rate) else {
                        continue;
                    };
                    let angle = key_angle(*key);
                    let rotation = if rotating { angle + spin * approach.shown } else { angle };
                    let part = RingPart::Tap {
                        key: *key,
                        style: *style,
                        is_head: *is_head,
                        guide: approach.guide,
                    };
                    let point = Point::polar(approach.distance / RING, angle);
                    push(
                        1,
                        part,
                        point,
                        rotation,
                        approach.scale,
                        1.0,
                        note.modifiers,
                        note.is_each,
                    );
                }
                SceneShape::Hold { key, speed, end } => {
                    if at >= *end {
                        continue;
                    }
                    let timing = at - note.time;
                    let speed = speed * scroll[0];
                    let Some(approach) = approach(timing, speed, rate) else {
                        continue;
                    };
                    let (head, tail, guide) = if approach.distance <= START {
                        (START, START, approach.guide)
                    } else {
                        let head = approach.distance.min(RING);
                        let tail = (at - end) * speed + RING;
                        (head, tail.max(START), Some((head / RING).abs().min(1.0)))
                    };
                    let angle = key_angle(*key);
                    let point = Point::polar(head / RING, angle);
                    let tail_end = Point::polar(tail / RING, angle);
                    let part = RingPart::Hold {
                        key: *key,
                        played,
                        tail_x: tail_end.x,
                        tail_y: tail_end.y,
                        has_tail: approach.distance > START && (at - end) * speed + RING >= START,
                        guide,
                    };
                    let opacity = if played == Played::Missed { 0.5 } else { 1.0 };
                    push(
                        1,
                        part,
                        point,
                        angle,
                        approach.scale,
                        opacity,
                        note.modifiers,
                        note.is_each,
                    );
                }
                SceneShape::Touch {
                    area,
                    speed,
                    end,
                    firework,
                } => {
                    match end {
                        Some(end) if at >= *end => continue,
                        None if matches!(played, Played::Hit | Played::Missed | Played::Holding) => continue,
                        None if fades_unplayed && at >= stacks::touch_end(note.time, false) => continue,
                        _ => {}
                    }
                    let Some((spread, opacity)) = touch_approach(at - note.time, speed * scroll[1]) else {
                        continue;
                    };
                    let timing = at - note.time;
                    let hold = end.map(|end| {
                        let length = end - note.time;
                        if length > 0.0 {
                            (timing / length).clamp(0.0, 1.0)
                        } else {
                            1.0
                        }
                    });
                    let point = touch_center(*area);
                    let rotation = if point == Point::CENTER {
                        0.0
                    } else {
                        point.x.atan2(point.y).to_degrees() + 180.0
                    };
                    let part = RingPart::Touch {
                        area: *area,
                        spread,
                        has_border: timing >= 0.0,
                        hold,
                        firework: *firework,
                    };
                    // Unlike a Tap, a stationary Touch cannot leave the screen on its own.
                    // Only a preview without input owns this lifetime. Live judgments decide their own end.
                    let opacity = if end.is_none() && fades_unplayed && timing > 0.0 {
                        opacity * (1.0 - timing / crate::lines::FADE_OUT)
                    } else if end.is_some() && played == Played::Missed {
                        opacity * 0.5
                    } else {
                        opacity
                    };
                    let layer = if end.is_some() { 3 } else { 4 };
                    push(layer, part, point, rotation, 1.0, opacity, note.modifiers, note.is_each);
                }
                SceneShape::Path {
                    track,
                    path,
                    timing,
                    modifiers,
                    is_each,
                    speed,
                    has_star,
                    fades_in,
                    fan,
                    ..
                } => {
                    let Some(progress) = timing.progress(at) else {
                        continue;
                    };
                    // Only the arrows follow the fade offset. A delayed track can start after its guide.
                    let fade_in = note.time - 3.926_913 / (speed * scroll[0]) + fade_offset;
                    if let Some(opacity) = path_opacity(at, fade_in, note.time, *fades_in) {
                        let first = path.point_at(0.0);
                        let passed = passed(note.id, *track)
                            .filter(|passed| passed.is_finite())
                            .map_or(progress, |passed| passed.clamp(0.0, 1.0));
                        let part = RingPart::SlidePath {
                            track: *track,
                            progress,
                            passed,
                        };
                        push(0, part, first, 0.0, 1.0, opacity, *modifiers, *is_each);
                    }
                    if *has_star && at > note.time {
                        let (alpha, scale) = if at <= timing.start {
                            let wait = timing.start - note.time;
                            let alpha = if wait > 0.0 {
                                (1.0 - (timing.start - at) / wait).clamp(0.0, 1.0)
                            } else {
                                1.0
                            };
                            (alpha, alpha + 0.5)
                        } else {
                            (1.0, 1.5)
                        };
                        let mut stars = vec![(path, None)];
                        if let Some([counterclockwise, clockwise]) = fan {
                            stars.push((counterclockwise, Some(FanStar::Counterclockwise)));
                            stars.push((clockwise, Some(FanStar::Clockwise)));
                        }
                        for (line, fan) in stars {
                            let part = RingPart::SlideStar { track: *track, fan };
                            let point = line.point_at(progress);
                            let rotation = heading(line, progress);
                            push(2, part, point, rotation, scale, alpha, *modifiers, *is_each);
                        }
                    }
                }
            }
        }
        // Earlier notes are drawn on top, so later ones come first within each layer; the sort is stable for the
        // parts of one note.
        drawn.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.total_cmp(&a.1)));
        let each_lines = self.each_lines(&drawn, &played);
        let touch_stacks = touch_stacks(&drawn);
        RingFrame {
            notes: drawn.into_iter().map(|(_, _, note)| note).collect(),
            each_lines,
            touch_stacks,
        }
    }

    fn each_lines(
        &self,
        drawn: &[(u8, f64, DrawnRingNote)],
        played: impl Fn(&SceneNote) -> Played,
    ) -> Vec<DrawnEachLine> {
        let head = |index: usize| {
            let note = &self.notes[index];
            if played(note) != Played::Waiting {
                return None;
            }
            drawn.iter().map(|(_, _, drawn)| drawn).find(|drawn| {
                drawn.id == note.id
                    && matches!(
                        drawn.part,
                        RingPart::Tap { guide: Some(_), .. } | RingPart::Hold { guide: Some(_), .. }
                    )
            })
        };
        self.pairs
            .iter()
            .filter_map(|pair| {
                let [a, b] = pair.notes.map(head);
                let (a, b) = (a?, b?);
                Some(DrawnEachLine {
                    from: key_angle(pair.from),
                    span: 45.0 * f64::from(pair.keys),
                    radius: a.x.hypot(a.y).max(START / RING),
                    hold_count: u8::from(matches!(a.part, RingPart::Hold { .. }))
                        + u8::from(matches!(b.part, RingPart::Hold { .. })),
                    opacity: a.opacity.min(b.opacity),
                })
            })
            .collect()
    }
}

impl SceneNote {
    /// When the note is over, for auto play.
    fn end(&self) -> f64 {
        match self.shape {
            SceneShape::Hold { end, .. } => end,
            SceneShape::Touch { end, .. } => end.unwrap_or(self.time),
            SceneShape::Tap { .. } | SceneShape::Path { .. } => self.time,
        }
    }
}

/// How a Tap, a Hold or a head approaches the ring at one moment.
struct Approach {
    /// How far from the center it is, in MajdataPlay's units.
    distance: f64,
    scale: f64,
    /// The radius of its guide circle, with the ring as radius 1, while it shows.
    guide: Option<f64>,
    /// How many seconds it has been drawn, for a turning star.
    shown: f64,
}

/// Where a note that reaches the ring `timing` seconds from now (negative before its time) is, or `None` while it is
/// too small to see.
fn approach(timing: f64, speed: f64, rate: f64) -> Option<Approach> {
    let distance = timing * speed + RING;
    let grown = distance * rate + (1.0 - rate * START);
    if grown < 0.0 || speed == 0.0 {
        return None;
    }
    let shown = (timing - appears(speed, rate)).max(0.0);
    Some(if distance < START {
        Approach {
            distance: START,
            scale: grown,
            guide: (grown > 0.3).then_some(INNER_RADIUS),
            shown,
        }
    } else {
        Approach {
            distance,
            scale: 1.0,
            guide: Some((distance / RING).abs()),
            shown,
        }
    })
}

/// When a Tap, a Hold or a slide's head moving at `speed` starts to grow, in seconds from its time: negative, as it
/// grows before its time. Also how long a turning star has turned.
fn appears(speed: f64, rate: f64) -> f64 {
    ((-(1.0 - rate * START) / rate) - RING) / speed
}

/// How many seconds before its time a Touch at the touch `speed` starts to show.
fn touch_time(speed: f64) -> f64 {
    3.209_385_682 * speed.powf(-0.954_962_175_2)
}

/// How far a Touch's pieces are spread and how opaque it is `timing` seconds from its time, or `None` before it
/// shows.
fn touch_approach(timing: f64, speed: f64) -> Option<(f64, f64)> {
    let whole = touch_time(speed);
    if !whole.is_finite() || -timing >= whole {
        return None;
    }
    let moving = 0.8 * whole;
    let fading = 0.2 * whole;
    if -timing >= moving {
        return Some((1.0, ((whole + timing) / fading).clamp(0.0, 1.0)));
    }
    let at = timing.min(0.0);
    let pow = -(8.0 * (at * 0.43 / moving) - 0.85).exp() + 0.42;
    let distance = (pow * FAN_START / 0.4).clamp(0.0, FAN_START);
    Some((distance / FAN_START, 1.0))
}

/// How opaque a slide's path is at `at`, or `None` before it shows.
fn path_opacity(at: f64, fade_in: f64, head: f64, fades_in: bool) -> Option<f64> {
    if at < fade_in {
        return None;
    }
    if !fades_in {
        return Some(1.0);
    }
    let complete = head - 0.05;
    let duration = (complete - fade_in).clamp(0.0, 0.2);
    let cutoff = fade_in + duration;
    Some(if at > complete {
        1.0
    } else if at > cutoff || duration <= 0.0 {
        0.5
    } else {
        0.5 * (1.0 - (cutoff - at) / duration)
    })
}

/// The direction a star moves at `progress` along `path`, in degrees clockwise from up.
fn heading(path: &Path, progress: f64) -> f64 {
    const STEP: f64 = 1e-3;
    let (from, to) = if progress + STEP <= 1.0 {
        (path.point_at(progress), path.point_at(progress + STEP))
    } else {
        (path.point_at(progress - STEP), path.point_at(progress))
    };
    (to.x - from.x).atan2(to.y - from.y).to_degrees()
}

/// The center of a touch area as MajdataPlay places it, with the ring as radius 1.
pub fn touch_center(area: TouchArea) -> Point {
    let index = f64::from(area.index().max(1) - 1);
    let (radius, angle) = match area.group() {
        TouchGroup::A => (4.0, 22.5 + 45.0 * index),
        TouchGroup::B => (2.2, 22.5 + 45.0 * index),
        TouchGroup::C => return Point::CENTER,
        TouchGroup::D => (4.1, 45.0 * index),
        TouchGroup::E => (3.1, 45.0 * index),
    };
    Point::polar(radius / RING, angle)
}

/// The `<HS*x>` multiplier in effect at `beat`.
fn speed_multiplier(playfield: &RingPlayfield, beat: Rational) -> f64 {
    playfield.speed_at(SpeedTarget::Notes, beat).to_f64()
}

/// Marks the notes that share a beat with another of their kind: Taps, Holds, heads, Touches and Touch Holds count
/// together, and slide paths count apart. Mines never count.
fn mark_eaches(notes: &mut [SceneNote]) {
    let mut start = 0;
    while start < notes.len() {
        let time = notes[start].time;
        let end = start + notes[start..].iter().take_while(|note| note.time == time).count();
        let group = &mut notes[start..end];
        let heads = group
            .iter()
            .filter(|note| !matches!(note.shape, SceneShape::Path { .. }) && !note.modifiers.is_mine)
            .count();
        let paths = group
            .iter()
            .filter(|note| matches!(&note.shape, SceneShape::Path { modifiers, .. } if !modifiers.is_mine))
            .count();
        for note in group {
            match &mut note.shape {
                SceneShape::Path { modifiers, is_each, .. } => *is_each = paths > 1 && !modifiers.is_mine,
                _ => note.is_each = heads > 1 && !note.modifiers.is_mine,
            }
        }
        start = end;
    }
}

/// The Touches shown in each area, front first, when there is more than one (D812).
fn touch_stacks(drawn: &[(u8, f64, DrawnRingNote)]) -> Vec<DrawnTouchStack> {
    let mut areas: Vec<(TouchArea, Vec<(f64, &DrawnRingNote)>)> = Vec::new();
    for (_, time, note) in drawn {
        let RingPart::Touch { area, .. } = note.part else {
            continue;
        };
        match areas.iter_mut().find(|(shown, _)| *shown == area) {
            Some((_, touches)) => touches.push((*time, note)),
            None => areas.push((area, vec![(*time, note)])),
        }
    }
    areas
        .into_iter()
        .filter(|(_, touches)| touches.len() > 1)
        .map(|(_, mut touches)| {
            touches.sort_by(|a, b| a.0.total_cmp(&b.0));
            let front = touches[0].1;
            DrawnTouchStack {
                x: front.x,
                y: front.y,
                behind: touches[1..]
                    .iter()
                    .take(2)
                    .map(|(_, note)| (note.modifiers, note.is_each))
                    .collect(),
                opacity: front.opacity,
            }
        })
        .collect()
}

/// The notes that each-lines join (D811): on each beat, the Taps, Holds and slide heads that are not mines, in the
/// order of `notes`, each with the next on another key. An arc goes the short way round, from the later note's key
/// when the two keys are opposite, as MajdataPlay picks it.
fn each_pairs(notes: &[SceneNote]) -> Vec<EachPair> {
    let key = |note: &SceneNote| match note.shape {
        SceneShape::Tap { key, .. } | SceneShape::Hold { key, .. } if !note.modifiers.is_mine => Some(key),
        _ => None,
    };
    let mut pairs = Vec::new();
    let mut start = 0;
    while start < notes.len() {
        let time = notes[start].time;
        let end = start + notes[start..].iter().take_while(|note| note.time == time).count();
        let heads: Vec<(usize, Key)> = (start..end)
            .filter_map(|index| Some((index, key(&notes[index])?)))
            .collect();
        for pair in heads.windows(2) {
            let [(first, a), (second, b)] = [pair[0], pair[1]];
            let clockwise = |from: Key, to: Key| (to.number() + 8 - from.number()) % 8;
            let ahead = clockwise(a, b);
            if ahead == 0 {
                continue;
            }
            let (from, keys) = if ahead < 4 { (a, ahead) } else { (b, clockwise(b, a)) };
            pairs.push(EachPair {
                notes: [first, second],
                from,
                keys,
            });
        }
        start = end;
    }
    pairs
}

mod stacks;
pub use stacks::TouchAppearance;

#[cfg(test)]
mod tests;
