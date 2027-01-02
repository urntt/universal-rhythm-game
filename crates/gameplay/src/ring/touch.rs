//! Touch judgment of ring charts (D306).
//!
//! [`TouchJudge`] plays a ring chart on a touch screen. Each finger is a point of the ring playfield, in the
//! coordinates of [`urg_urc::geometry`], and covers the touch areas that [`geometry::touch_area_at`] gives for its
//! center and for eight points around it at [`TouchJudge::finger_radius`]. A finger that comes down or moves into an
//! area touches it, and the area stays down while any finger covers it, as on MajdataPlay's touch screen: the judge
//! underneath is a [`KeyJudge`] given [`KeyJudge::press_area`] and [`KeyJudge::release_area`] as areas are first
//! covered and last left, so a second finger on an area that is already down is not a new touch.
//!
//! By default Taps, Holds and slide heads are played by the A area of their key, Touches by their own area and slide
//! paths by the areas they run through ([`TouchJudge::SCHEMES`]). Other [`Schemes`] can be given; keys can be
//! pressed too, for a screen with buttons around it.

use std::collections::BTreeMap;

use urg_core::Span;
use urg_playback::Timeline;
use urg_urc::Chart;
use urg_urc::geometry::{self, Path, Point};
use urg_urc::ring::{RingNoteKind, SlideHead, TouchArea, TouchGroup};

use super::keys::{AREA_COUNT, AUTO_GAP, AUTO_TAP_FRAMES, area_position, touch_area_of_key};
use super::{ButtonScheme, FRAME, Judgment, KeyJudge, Rules, Schemes, Score, SlideScheme, TouchScheme};
use crate::JudgeError;
use crate::replay::{AutoTouches, MAX_AUTO_TOUCHES, Touch};

/// How far from its center a finger reaches by default, in units of the ring's radius: URG's own choice, about the
/// size of a fingertip on a phone held in portrait.
pub const FINGER_RADIUS: f64 = 0.05;

/// Sample the center of a contact, then eight points on its perimeter clockwise from the top.
/// A nonpositive or nonfinite radius covers only the center. The judge and the ring preview
/// share this stencil so that boundaries have the same behavior in both.
pub fn contact_samples(center: Point, radius: f64) -> impl Iterator<Item = Point> {
    let count = if radius.is_finite() && radius > 0.0 { 8 } else { 0 };
    std::iter::once(center).chain((0..count).map(move |step| {
        let (sin, cos) = (f64::from(step) * 45.0).to_radians().sin_cos();
        Point {
            x: center.x + radius * sin,
            y: center.y + radius * cos,
        }
    }))
}

/// A base contact radius with independent additional reach for each ring group.
/// Distances are fractions of the ring radius. The defaults preserve the nine-point stencil.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContactRadii {
    base: f64,
    extra: [f64; 5],
}

impl Default for ContactRadii {
    fn default() -> Self {
        Self::new(FINGER_RADIUS)
    }
}

fn nonnegative(radius: f64) -> f64 {
    if radius.is_finite() { radius.max(0.0) } else { 0.0 }
}

impl ContactRadii {
    /// Starts with a uniform radius. Nonfinite and negative distances mean zero.
    pub fn new(base: f64) -> Self {
        Self {
            base: nonnegative(base),
            extra: [0.0; 5],
        }
    }

    /// Replaces a group's extension. Nonfinite and negative distances mean zero.
    #[must_use]
    pub fn with_extra(mut self, group: TouchGroup, extra: f64) -> Self {
        self.extra[group as usize] = nonnegative(extra);
        self
    }

    /// Radius shared by all five groups.
    pub fn base(self) -> f64 {
        self.base
    }

    /// Group-specific reaches, including the base radius, in A through E order.
    pub fn reaches(self) -> impl Iterator<Item = (TouchGroup, f64)> {
        use TouchGroup::{A, B, C, D, E};
        [A, B, C, D, E]
            .map(|g| (g, self.base + self.extra[g as usize]))
            .into_iter()
    }

    /// Visit all samples that contribute to coverage. Several samples can hit the same area.
    /// Test intermediate rings so extending the reach does not skip a narrow sensor. Keep
    /// distances independent between groups, and cap work even for user-provided large radii.
    /// The last argument identifies samples attributed to extra group reach.
    pub fn visit(self, center: Point, mut hit: impl FnMut(Point, TouchArea, bool)) {
        for point in contact_samples(center, self.base) {
            hit(point, geometry::touch_area_at(point), false);
        }
        const STEP: f64 = FINGER_RADIUS / 4.0;
        for (group, reach) in self.reaches() {
            let extra = self.extra[group as usize];
            let steps = ((extra / STEP).ceil() as u32).min(64);
            for i in 1..=steps {
                let radius = if i == steps {
                    reach
                } else {
                    self.base + STEP * f64::from(i)
                };
                for point in contact_samples(center, radius).skip(1) {
                    let area = geometry::touch_area_at(point);
                    if area.group() == group {
                        hit(point, area, true);
                    }
                }
            }
        }
    }
}

/// The most distance, in units of the ring's radius, between two moves of auto play's finger along a slide path, so
/// that no area is skipped however fast the slide.
pub const AUTO_STEP: f64 = 0.02;

/// A touch on the screen, by the areas it covers.
#[derive(Debug, Clone, PartialEq)]
struct Finger {
    areas: Vec<TouchArea>,
}

/// How one finger of auto play moves while it is down.
#[derive(Debug, Clone, PartialEq)]
enum Motion {
    /// It stays at one point.
    Still(Point),
    /// A connected slide keeps one finger down, with each section ending at its own song time.
    Along(Vec<(f64, Path)>),
}

/// One finger of auto play.
#[derive(Debug, Clone, PartialEq)]
struct Stroke {
    /// The touch ID, shared with the stroke before it that lets go of the spot for it.
    finger: u64,
    start: f64,
    end: f64,
    motion: Motion,
}

impl Stroke {
    fn first(&self) -> Point {
        match &self.motion {
            Motion::Still(point) => *point,
            Motion::Along(paths) => paths.first().map_or(Point::CENTER, |(_, path)| path.point_at(0.0)),
        }
    }
}

/// The touch judge of a ring chart. See the [module documentation](self) for how touches play.
///
/// Feed it [`TouchJudge::touch_down`], [`TouchJudge::touch_move`] and [`TouchJudge::touch_up`] in time order, with
/// song times and playfield points (`y` up), and call [`TouchJudge::advance`] now and then. As for [`KeyJudge`], what
/// happens at a time is settled only once the judge moves past it, and [`TouchJudge::finish`] settles the rest.
#[derive(Debug, Clone)]
pub struct TouchJudge {
    judge: KeyJudge,
    radii: ContactRadii,
    /// By touch ID.
    fingers: BTreeMap<u64, Finger>,
    /// How many fingers cover each area, in the order of the key judge's areas.
    covered: [u32; AREA_COUNT],
    /// Auto play's fingers, sorted by start.
    strokes: Vec<Stroke>,
    rate: f64,
}

impl TouchJudge {
    /// Taps, Holds and slide heads are hit by the A area of their key, Touches by their own area, and slide paths
    /// are touched area after area.
    pub const SCHEMES: Schemes = Schemes {
        buttons: ButtonScheme::Keys,
        touch: TouchScheme::Areas,
        slide: SlideScheme::Areas,
    };

    /// A judge for the ring notes of `chart` played at `rate` on a touch screen, with [`TouchJudge::SCHEMES`] and the
    /// default rules.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::new`].
    pub fn new(chart: &Chart, rate: f64) -> Result<Self, JudgeError> {
        Self::with_rules(chart, rate, Self::SCHEMES, Rules::default())
    }

    /// A judge that plays each kind of note as `schemes` says, with `rules`. Touches of [`TouchScheme::Keys`] are
    /// played by the A area of their number, and slide paths of [`SlideScheme::Keys`] by the A areas of their keys
    /// only, since B areas press no key.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::with_rules`].
    pub fn with_rules(chart: &Chart, rate: f64, schemes: Schemes, rules: Rules) -> Result<Self, JudgeError> {
        let judge = KeyJudge::with_rules(chart, rate, schemes, rules)?;
        let mut touch = Self {
            judge,
            radii: ContactRadii::default(),
            fingers: BTreeMap::new(),
            covered: [0; AREA_COUNT],
            strokes: Vec::new(),
            rate,
        };
        touch.strokes = touch.plan(chart, schemes);
        Ok(touch)
    }

    /// The same judge, with fingers that reach `radius` from their center, in units of the ring's radius. A radius
    /// that is not a finite number of at least zero is taken as zero, a finger that is only its center.
    #[must_use]
    pub fn with_finger_radius(mut self, radius: f64) -> Self {
        self.radii.base = nonnegative(radius);
        self
    }

    /// How far from its center a finger reaches.
    pub fn finger_radius(&self) -> f64 {
        self.radii.base()
    }

    /// Use this base and group-specific reach for subsequent touch samples.
    #[must_use]
    pub fn with_contact_radii(mut self, radii: ContactRadii) -> Self {
        self.radii = radii;
        self
    }

    /// The key judge underneath, for what it tells: [`KeyJudge::is_area_down`], [`KeyJudge::part_count`] and the
    /// rest.
    pub fn key_judge(&self) -> &KeyJudge {
        &self.judge
    }

    /// The judgments made so far, in the order they were made.
    pub fn judgments(&self) -> &[Judgment] {
        self.judge.judgments()
    }

    /// The score of the judgments so far.
    pub fn score(&self) -> Score {
        self.judge.score()
    }

    /// How many touches are on the screen.
    pub fn touches_down(&self) -> usize {
        self.fingers.len()
    }

    /// The areas that touch `id` covers, or `None` when it is not down.
    pub fn areas_of(&self, id: u64) -> Option<&[TouchArea]> {
        self.fingers.get(&id).map(|finger| finger.areas.as_slice())
    }

    /// The touch areas a finger at `x`, `y` covers, each once, in the order of the key judge's areas.
    pub fn areas_at(&self, x: f64, y: f64) -> Vec<TouchArea> {
        let mut areas = Vec::with_capacity(9);
        self.radii.visit(Point { x, y }, |_, area, _| {
            if !areas.contains(&area) {
                areas.push(area);
            }
        });
        areas.sort_by_key(|&area| area_position(area));
        areas
    }

    /// When the judge next has something to settle with no new input, as [`KeyJudge::next_event`] says.
    pub fn next_event(&self) -> Option<f64> {
        self.judge.next_event()
    }

    /// How far the player has passed along path `track` of slide `id`, as [`KeyJudge::path_passed`] says (D310).
    pub fn path_passed(&self, id: urg_urc::ObjectId, track: usize) -> Option<f64> {
        self.judge.path_passed(id, track)
    }

    /// [`KeyJudge::paths_passed`] of the judge.
    pub fn paths_passed(&self) -> Vec<super::PathPassed> {
        self.judge.paths_passed()
    }

    /// A new touch `id` at song time `at` at the playfield point `x`, `y`: every area it covers that no other touch
    /// covers is touched. A touch that is already down with the same ID is lifted first.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::NotFinite`] for a time or position that is not finite and [`JudgeError::InputInThePast`]
    /// for a time before the last input or the last [`TouchJudge::advance`]; the judge is left as it was.
    pub fn touch_down(&mut self, id: u64, at: f64, x: f64, y: f64) -> Result<(), JudgeError> {
        check_point(x, y)?;
        self.judge.settle(at)?;
        if let Some(finger) = self.fingers.remove(&id) {
            self.leave(&finger.areas, at)?;
        }
        let areas = self.areas_at(x, y);
        self.enter(&areas, at)?;
        self.fingers.insert(id, Finger { areas });
        Ok(())
    }

    /// Touch `id` moving to the playfield point `x`, `y` at song time `at`. Areas it moves into that were up are
    /// touched, as a finger sliding onto them does, before areas it leaves that no other touch covers go up.
    ///
    /// A touch that is not down starts to be held there without a new touch, as when play picks up again after a
    /// pause: its areas count as held, so a Hold, Touch Hold or slide path caught again goes on, but they hit no Tap,
    /// Hold head, slide head or Touch.
    ///
    /// # Errors
    ///
    /// The same as [`TouchJudge::touch_down`].
    pub fn touch_move(&mut self, id: u64, at: f64, x: f64, y: f64) -> Result<(), JudgeError> {
        check_point(x, y)?;
        self.judge.settle(at)?;
        let areas = self.areas_at(x, y);
        match self.fingers.insert(id, Finger { areas: areas.clone() }) {
            Some(before) => {
                let new: Vec<TouchArea> = areas
                    .iter()
                    .copied()
                    .filter(|area| !before.areas.contains(area))
                    .collect();
                let gone: Vec<TouchArea> = before
                    .areas
                    .iter()
                    .copied()
                    .filter(|area| !areas.contains(area))
                    .collect();
                self.enter(&new, at)?;
                self.leave(&gone, at)?;
            }
            None => {
                for &area in &areas {
                    self.covered[area_position(area)] += 1;
                }
                let held: Vec<TouchArea> = self
                    .fingers
                    .values()
                    .flat_map(|finger| finger.areas.iter().copied())
                    .collect();
                self.judge.hold_areas(at, &held)?;
            }
        }
        Ok(())
    }

    /// Touch `id` leaving the screen at song time `at`: the areas no other touch covers go up. A touch that is not
    /// down is ignored.
    ///
    /// # Errors
    ///
    /// The same as [`TouchJudge::touch_down`], for the time.
    pub fn touch_up(&mut self, id: u64, at: f64) -> Result<(), JudgeError> {
        self.judge.settle(at)?;
        if let Some(finger) = self.fingers.remove(&id) {
            self.leave(&finger.areas, at)?;
        }
        Ok(())
    }

    /// Gives one touch input of a replay to the judge.
    ///
    /// # Errors
    ///
    /// The same as [`TouchJudge::touch_down`].
    pub fn take(&mut self, touch: &Touch) -> Result<(), JudgeError> {
        match *touch {
            Touch::Down { id, at, x, y } => self.touch_down(id, at, x, y),
            Touch::Move { id, at, x, y } => self.touch_move(id, at, x, y),
            Touch::Up { id, at } => self.touch_up(id, at),
        }
    }

    /// Key `key` (1 to 8) goes down at song time `at`, as [`KeyJudge::press`] says: a key and its A area count as
    /// one key down.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::press`].
    pub fn press(&mut self, key: u8, at: f64) -> Result<(), JudgeError> {
        self.judge.press(key, at)
    }

    /// Key `key` (1 to 8) goes up at song time `at`, as [`KeyJudge::release`] says.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::release`].
    pub fn release(&mut self, key: u8, at: f64) -> Result<(), JudgeError> {
        self.judge.release(key, at)
    }

    /// Sets which keys (1 to 8) are down at song time `at`, as [`KeyJudge::hold_keys`] says. Touches are left as
    /// they are.
    ///
    /// # Errors
    ///
    /// The same as [`KeyJudge::hold_keys`].
    pub fn hold_keys(&mut self, at: f64, keys: &[u8]) -> Result<(), JudgeError> {
        self.judge.hold_keys(at, keys)
    }

    /// Touches that play the chart as well as fingers can, for VISION's auto play, given as a replay to a judge made
    /// the same way, such as with [`crate::replay::play_touches`] or one step at a time as the song plays.
    ///
    /// Each note gets a touch of its own, numbered in the order the touches start. A Tap, Hold or slide head is
    /// touched inside the A area of its key, and a Touch or Touch Hold at [`geometry::touch_position`] of its area,
    /// or of the A area of its number for [`TouchScheme::Keys`]. The touch goes up two frames later, or at the end of
    /// a Hold or Touch Hold. A slide path of [`SlideScheme::Areas`] or [`SlideScheme::HoldAnyKey`] is followed from
    /// the time its star starts to move to the time it stops, at uniform speed per timed section, every frame and every
    /// [`AUTO_STEP`]; a fan that ends the slide is followed by three touches, one along each of its lines. Mines,
    /// Touches of [`TouchScheme::Auto`] and paths of [`SlideScheme::Auto`] and [`SlideScheme::Keys`] get none. Where
    /// a touch would come down on an area that an earlier touch resting there still covers, the earlier touch goes up
    /// just before, so that the later one touches the area again, and the later one takes the earlier one's ID, so
    /// that [`crate::replay::humanize_touches`] keeps them in order; the earlier note may then not be a Critical
    /// Perfect. A slide path that runs where the finger of an earlier path runs, while it already takes areas, is done
    /// by that finger, early, as it would be for a player. Times of frames are real seconds, scaled by the
    /// rate.
    ///
    /// # Errors
    ///
    /// Returns [`JudgeError::AutoTouchLimit`] instead of a partial replay when it would exceed
    /// [`MAX_AUTO_TOUCHES`], or [`JudgeError::NotFinite`] for a non-finite event time.
    pub fn auto_touches(&self) -> Result<Vec<Touch>, JudgeError> {
        self.generate_touches(MAX_AUTO_TOUCHES)
    }

    fn generate_touches(&self, limit: usize) -> Result<Vec<Touch>, JudgeError> {
        let frame = FRAME * self.rate;
        let mut touches = AutoTouches::new(limit);
        for stroke in &self.strokes {
            let id = stroke.finger;
            let first = stroke.first();
            touches.push(Touch::Down {
                id,
                at: stroke.start,
                x: first.x,
                y: first.y,
            })?;
            if let Motion::Along(paths) = &stroke.motion {
                let mut start = stroke.start;
                for (end, path) in paths {
                    let span = end - start;
                    let by_time = (span / frame).ceil();
                    let by_length = (path.length() / AUTO_STEP).ceil();
                    let steps = by_time.max(by_length).max(1.0) as u32;
                    // Check the entire section, including a saturated count, before sampling it.
                    touches.check_room(steps as usize)?;
                    for (fraction, point) in path.samples(steps).skip(1) {
                        touches.push(Touch::Move {
                            id,
                            // Preserve exact joints and keep the last move at the lift.
                            at: if fraction == 1.0 {
                                *end
                            } else {
                                (start + span * fraction).min(*end)
                            },
                            x: point.x,
                            y: point.y,
                        })?;
                    }
                    start = *end;
                }
            }
            touches.push(Touch::Up { id, at: stroke.end })?;
        }
        Ok(touches.finish())
    }

    /// Settles everything that happened before song time `now`, as [`KeyJudge::advance`] does.
    pub fn advance(&mut self, now: f64) {
        self.judge.advance(now);
    }

    /// Settles the rest of the chart, as if playback went on with the touches as they are.
    pub fn finish(&mut self) {
        self.judge.finish();
    }

    /// Touches each of `areas` that no touch covered, and counts the touch on the others.
    fn enter(&mut self, areas: &[TouchArea], at: f64) -> Result<(), JudgeError> {
        for &area in areas {
            let count = &mut self.covered[area_position(area)];
            *count += 1;
            if *count == 1 {
                self.judge.press_area(area, at)?;
            }
        }
        Ok(())
    }

    /// Lets go of each of `areas` that no touch covers any more.
    fn leave(&mut self, areas: &[TouchArea], at: f64) -> Result<(), JudgeError> {
        for &area in areas {
            let count = &mut self.covered[area_position(area)];
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.judge.release_area(area, at)?;
            }
        }
        Ok(())
    }

    /// Auto play's fingers for `chart`.
    fn plan(&self, chart: &Chart, schemes: Schemes) -> Vec<Stroke> {
        let tempo = &chart.timing.tempo;
        let timeline = Timeline::new(tempo.clone(), chart.timing.offset);
        let tap_length = AUTO_TAP_FRAMES * FRAME * self.rate;
        let mut strokes = Vec::new();
        for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
            if note.modifiers.is_mine {
                continue;
            }
            let time = timeline.seconds_at(note.beat);
            let end_of = |duration: &Span| {
                duration
                    .end_beat(note.beat, tempo)
                    .map_or(time, |end| timeline.seconds_at(end))
                    .max(time)
            };
            let rest = |point: Point, end: Option<f64>| Stroke {
                finger: 0,
                start: time,
                end: end.unwrap_or(time + tap_length),
                motion: Motion::Still(point),
            };
            let area_point = |area: TouchArea| match (schemes.touch, area.index()) {
                (TouchScheme::Auto, _) => None,
                (TouchScheme::Keys, 1..=8) => urg_urc::ring::Key::new(area.index())
                    .ok()
                    .map(|key| geometry::touch_position(touch_area_of_key(key))),
                _ => Some(geometry::touch_position(area)),
            };
            match &note.kind {
                RingNoteKind::Tap { key, .. } => {
                    strokes.push(rest(geometry::touch_position(touch_area_of_key(*key)), None));
                }
                RingNoteKind::Hold { key, duration } => {
                    let end = Some(end_of(duration));
                    strokes.push(rest(geometry::touch_position(touch_area_of_key(*key)), end));
                }
                RingNoteKind::Touch { area, .. } => strokes.extend(area_point(*area).map(|point| rest(point, None))),
                RingNoteKind::TouchHold { area, duration, .. } => {
                    let end = Some(end_of(duration));
                    strokes.extend(area_point(*area).map(|point| rest(point, end)));
                }
                RingNoteKind::Slide { key, head, tracks } => {
                    if !matches!(head, SlideHead::Hidden { .. }) {
                        strokes.push(rest(geometry::touch_position(touch_area_of_key(*key)), None));
                    }
                    if !matches!(schemes.slide, SlideScheme::Areas | SlideScheme::HoldAnyKey) {
                        continue;
                    }
                    for track in tracks {
                        let (start, end) = timeline.slide_times(note.beat, track);
                        let lines = geometry::slide_contact_lines(&track.segments);
                        let middle = lines.len() / 2;
                        for (index, line) in lines.enumerate() {
                            // Holding anything is enough, so one finger along the middle line does.
                            if schemes.slide == SlideScheme::HoldAnyKey && index != middle {
                                continue;
                            }
                            strokes.push(Stroke {
                                finger: 0,
                                start,
                                end,
                                motion: Motion::Along(timeline.slide_paths(*key, &line, track, note.beat)),
                            });
                        }
                    }
                }
                RingNoteKind::Raw { .. } => {}
            }
        }
        // A stable sort keeps the order of the chart for strokes that start together.
        strokes.sort_by(|a, b| a.start.total_cmp(&b.start));
        for (index, stroke) in strokes.iter_mut().enumerate() {
            stroke.finger = index as u64;
        }
        self.lift_before_touching_again(&mut strokes);
        strokes
    }

    /// Ends each resting stroke just before a later stroke comes down on an area it covers, and gives the later
    /// stroke its touch ID, so that moving touches in time keeps the two apart.
    fn lift_before_touching_again(&self, strokes: &mut [Stroke]) {
        let gap = AUTO_GAP * self.rate;
        for later in 1..strokes.len() {
            let start = strokes[later].start;
            let first = strokes[later].first();
            let areas = self.areas_at(first.x, first.y);
            for earlier in 0..later {
                let stroke = &strokes[earlier];
                let Motion::Still(point) = stroke.motion else {
                    continue;
                };
                if stroke.start >= start || stroke.end < start {
                    continue;
                }
                if self.areas_at(point.x, point.y).iter().any(|area| areas.contains(area)) {
                    let (lifted, finger) = ((start - gap).max(stroke.start), stroke.finger);
                    strokes[earlier].end = lifted;
                    strokes[later].finger = finger;
                }
            }
        }
    }
}

fn check_point(x: f64, y: f64) -> Result<(), JudgeError> {
    for value in [x, y] {
        if !value.is_finite() {
            return Err(JudgeError::NotFinite(value));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
