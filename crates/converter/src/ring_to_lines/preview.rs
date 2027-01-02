//! In-memory slide previews. Exporting still samples independent Drags (D278).

use super::*;
use urg_urc::ring::NoteModifiers;

/// One gesture for each original slide track, with a separate head when the source has one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlideTarget {
    /// Follow all the branches and settle once at the final key.
    Track,
    /// A single Flick where movement begins, after the wait.
    StartFlick,
    /// A single Flick where movement ends, in the middle of a fan.
    EndFlick,
}

/// A change of direction in the projected path, independent of note scroll speed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LanePoint {
    /// Fraction of the movement time, not of the distance. Always in 0..=1.
    pub elapsed: f64,
    /// Lane center in the generated line's coordinate system.
    pub x: f64,
}

/// A path belonging to one scoring object. Fans have three arms but only one target.
#[derive(Debug, Clone)]
pub struct LaneTrack {
    /// ID in the original ring.
    pub source: ObjectId,
    /// Index of the track in its source slide.
    pub track: usize,
    /// The shared head on the generated line, if visible.
    pub head: Option<ObjectId>,
    /// The unique target in the generated field, independent of the head.
    pub target: ObjectId,
    /// The first movement beat.
    pub start: Rational,
    /// The end of the last connected segment.
    pub end: Rational,
    /// Original flags of this track, not of its head.
    pub modifiers: NoteModifiers,
    /// One or three polylines. An entire-track Flick has none.
    pub arms: Vec<Vec<LanePoint>>,
}

/// A marked Touch's single firework, placed before any helper lines are reused.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LineFirework {
    /// Generated judgment ID, or the original Touch ID if a lane conflict suppressed its judgment.
    /// Generated IDs start above all source IDs, so simultaneous fireworks remain distinct.
    pub target: ObjectId,
    /// Final beat, including a Touch Hold's full duration.
    pub beat: Rational,
    /// Horizontal position in the generated field.
    pub x: f64,
    /// Height in the generated field.
    pub y: f64,
}

/// A generated line layout and the information needed to follow its original slide paths.
#[derive(Debug)]
pub struct LinePreview {
    /// A head and one settlement per track, along with all ordinary notes and helper lines.
    pub field: LinePlayfield,
    /// Source IDs and explanations for this layout only.
    pub report: Report,
    /// Additional noise areas when the mapping turns mines into blocking areas.
    pub areas: Vec<NoiseArea>,
    /// The individual tracks. No entry is made for a mine.
    pub tracks: Vec<LaneTrack>,
    /// Fireworks drawn by the player instead of extra colored lines.
    pub fireworks: Vec<LineFirework>,
}

/// Prepare one transient layout without changing the source chart or the options used for file export.
///
/// A whole-track `target` keeps a visible head separate and overrides `options.slide_flicks`.
/// On-line Touches share lanes with key notes. Only the first Touch in a vacant lane becomes a judgment.
/// The report identifies suppressed Touches. Every marked non-mine retains its original firework timing.
/// Pass `None` for independent Drags and their partial replacements. All layouts retain each
/// marked Touch's location for the player, even if the file export would omit fireworks.
///
/// # Errors
///
/// Returns the same timing, ID allocation and strict conversion errors as [`ring_to_lines`].
pub fn preview_lines(
    chart: &Chart,
    ring: &RingPlayfield,
    options: &Options,
    target: impl Into<Option<SlideTarget>>,
) -> Result<LinePreview, ConversionError> {
    let mut options = *options;
    let target = target.into();
    if target.is_some() {
        options.slide_flicks = SlideFlickLayout::None;
    }
    prepare_lines(chart, ring, &options, target, true)
}

/// MajdataPlay dev's ConvertTouchToLaneTap gives actual presses priority regardless of source order.
/// Compare exact beats, not rounded playback times. Mines and headless paths occupy no press.
pub(super) struct TouchLanes(HashMap<Rational, u16>);

impl TouchLanes {
    pub(super) fn new(ring: &RingPlayfield) -> Self {
        let mut lanes = HashMap::new();
        for note in &ring.notes {
            if note.modifiers.is_mine {
                continue;
            }
            let key = match note.kind {
                RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. } => key,
                RingNoteKind::Slide { key, head, .. } if !matches!(head, SlideHead::Hidden { .. }) => key,
                _ => continue,
            };
            *lanes.entry(note.beat).or_default() |= 1u16 << key.number();
        }
        Self(lanes)
    }

    pub(super) fn reserve(&mut self, beat: Rational, area: TouchArea) -> bool {
        // Bit zero is the gap between lanes four and five, shared by the center sensors.
        let lane = if area.group() == TouchGroup::C { 0 } else { area.index() };
        let mask = 1u16 << lane;
        let occupied = self.0.entry(beat).or_default();
        let vacant = *occupied & mask == 0;
        *occupied |= mask;
        vacant
    }
}

pub(super) fn lane_points(start: Key, path: &Path, timing: &SlideTiming) -> Vec<LanePoint> {
    let visits = geometry::judgment_areas(path);
    let first_x = visits.first().map_or_else(|| lane_x(start), |visit| area_x(visit.area));
    let mut points = vec![LanePoint {
        elapsed: 0.0,
        x: first_x,
    }];
    let last = visits.len().saturating_sub(1);
    for i in 1..=last.max(1) {
        let elapsed = if i >= last {
            1.0
        } else {
            // A speed change at a joint changes when an area is reached, not its geometry.
            timing.time_at(f64::midpoint(visits[i].enter, visits[i].leave))
        };
        let x = visits.get(i).map_or(first_x, |visit| area_x(visit.area));
        points.push(LanePoint { elapsed, x });
    }
    points
}

impl Context<'_> {
    pub(super) fn track_preview(
        &mut self,
        source: &urg_urc::ring::RingNote,
        start_key: Key,
        head: Option<ObjectId>,
        index: usize,
        track: &SlideTrack,
        mode: SlideTarget,
    ) -> Result<LaneTrack, ConversionError> {
        let tempo = self.tempo;
        let (begin, finish, _) = self.track_times(source.beat, track)?;
        let start = tempo.beat_at(begin).map_err(|_| self.overflow())?;
        let end = tempo.beat_at(finish).map_err(|_| self.overflow())?;
        let last_key = track.segments.last().map_or(start_key, |segment| segment.end);
        let (kind, beat, key) = match mode {
            SlideTarget::Track => (LineNoteKind::Drag, end, last_key),
            SlideTarget::StartFlick => (LineNoteKind::Flick, start, start_key),
            SlideTarget::EndFlick => (LineNoteKind::Flick, end, last_key),
        };
        let arms = if mode == SlideTarget::Track {
            track_paths(start_key, source.beat, track, tempo)
                .map_err(|_| self.overflow())?
                .into_iter()
                .map(|(path, timing)| lane_points(start_key, &path, &timing))
                .collect()
        } else {
            Vec::new()
        };
        let target = self.add(kind, beat, beat, lane_x(key))?;
        Ok(LaneTrack {
            source: source.id,
            track: index,
            head,
            target,
            start,
            end,
            modifiers: track.modifiers,
            arms,
        })
    }
}
