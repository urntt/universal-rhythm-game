//! Grade feedback in the auto-play preview. Display events never feed the score or sound schedule.

use std::collections::{HashMap, HashSet};

use urg_gameplay::demo::{Demo, Target};
use urg_gameplay::falling::Grade as LineGrade;
use urg_gameplay::ring::{Grade, Kind, Part, Timing};
use urg_library::local::{
    Adjustment, BreakLabel, Feedback, GradePosition, HoldLabel, LineFilter, PerfectLabel, RingFilter,
};
use urg_renderer::ring::touch_center;
use urg_urc::geometry::{Point, key_position};
use urg_urc::ring::{Key, RingNoteKind, TouchArea};
use urg_urc::{Chart, ObjectId};

/// Player display settings after resolving global and per-difficulty preferences.
#[derive(Debug, Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GradeStyle {
    /// Keep the previous HUD opt-out when restoring preferences.
    pub hud: bool,
    /// Where to draw ring labels.
    pub ring_grade: GradePosition,
    /// Where to draw falling labels.
    pub line_grade: GradePosition,
    /// How much detail to show for the top ring grade.
    pub perfect_label: PerfectLabel,
    /// Whether a Break shows its point value.
    pub break_label: BreakLabel,
    /// Whether the beginning of a Hold has a label.
    pub hold_label: HoldLabel,
    /// Which regular ring grades to show.
    pub note_filter: RingFilter,
    /// Which Touch grades to show.
    pub touch_filter: RingFilter,
    /// Which path grades to show.
    pub slide_filter: RingFilter,
    /// Which Break grades to show.
    pub break_filter: RingFilter,
    /// When to show a real timing direction on non-Break hits.
    pub fast_late: RingFilter,
    /// When to show a real timing direction on Break hits.
    pub break_fast_late: RingFilter,
    /// Which falling grades to show.
    pub line_filter: LineFilter,
    /// Optional song-time fade on approaching notes, including Holds.
    #[serde(default)]
    pub line_fade: urg_library::local::LineFade,
    /// Areas that pulse when a simulated finger enters.
    #[serde(default)]
    pub area_feedback: urg_library::local::AreaFeedback,
    /// Whether to draw the simulated contact radius and samples.
    #[serde(default)]
    pub touch_radius: urg_library::local::TouchRadius,
    /// Color scheme of the ring touch map.
    #[serde(default)]
    pub sensor_style: urg_library::local::SensorStyle,
    /// Main ring reading in the score area.
    #[serde(default)]
    pub ring_primary: urg_library::local::RingMeter,
    /// Optional second ring reading in the score area.
    #[serde(default = "default_ring_secondary")]
    pub ring_secondary: urg_library::local::RingMeter,
    /// Reading behind the notes in the middle of the ring.
    #[serde(default = "default_ring_center")]
    pub ring_center: urg_library::local::RingMeter,
    /// Arrow placement at joints on a chained ring Slide.
    #[serde(default)]
    pub slide_spacing: urg_library::local::SlideSpacing,
    /// Fallback color of a plain judgment line.
    #[serde(default)]
    pub line_indicator: urg_library::local::LineIndicator,
    /// Axes to reflect in the falling playfield.
    #[serde(default)]
    pub line_mirror: urg_library::local::Mirror,
    /// Aspect of the native falling canvas.
    #[serde(default)]
    pub line_aspect: urg_library::local::LineAspect,
    /// Placement of key grades near the rim, in percent. Zero hides them.
    pub outer_distance: u8,
    /// Placement of Touch grades, in percent. Zero hides them.
    pub inner_distance: u8,
    /// Live ring growth override, independent of the approach speed.
    #[serde(default)]
    pub appear_rate: Option<f64>,
    /// Live ring path fade-in offset in milliseconds.
    #[serde(default)]
    pub slide_fade_ms: Option<i16>,
    /// Visual multipliers resolved for the active playfield.
    #[serde(default)]
    pub feedback: Feedback,
}

fn default_ring_secondary() -> urg_library::local::RingMeter {
    crate::choices::CHOICES.ring_meters[1].id
}

fn default_ring_center() -> urg_library::local::RingMeter {
    crate::choices::CHOICES.ring_meters[2].id
}

impl Default for GradeStyle {
    fn default() -> Self {
        let choices = &crate::choices::CHOICES;
        Self {
            hud: true,
            ring_grade: choices.ring_grade[0].id,
            line_grade: choices.line_grade[0].id,
            perfect_label: choices.perfect_label[0].id,
            break_label: choices.break_label[0].id,
            hold_label: choices.hold_label[0].id,
            note_filter: choices.ring_filter[0].id,
            touch_filter: choices.ring_filter[0].id,
            slide_filter: choices.ring_filter[0].id,
            break_filter: choices.ring_filter[0].id,
            fast_late: choices.timing_default,
            break_fast_late: choices.timing_default,
            line_filter: choices.line_filter[0].id,
            line_fade: choices.line_fade[0].id,
            area_feedback: choices.area_feedback[0].id,
            touch_radius: choices.touch_radius[0].id,
            sensor_style: choices.sensor_style[0].id,
            ring_primary: choices.ring_meters[0].id,
            ring_secondary: choices.ring_meters[1].id,
            ring_center: choices.ring_meters[2].id,
            slide_spacing: choices.slide_spacing[0].id,
            line_indicator: choices.line_indicator[0].id,
            line_mirror: choices.mirror[0].id,
            line_aspect: choices.line_aspect[0].id,
            outer_distance: choices.grade_distance,
            inner_distance: choices.grade_distance,
            appear_rate: None,
            slide_fade_ms: None,
            feedback: Feedback::default(),
        }
    }
}

impl GradeStyle {
    pub(crate) fn ring_motion(self) -> urg_renderer::ring::RingMotion {
        urg_renderer::ring::RingMotion {
            is_star_rotation: self.feedback.star_rotation,
            appear_rate: self.appear_rate,
            slide_fade_in_offset: self.slide_fade_ms.map(|ms| f64::from(ms) / 1000.0),
        }
    }

    pub(crate) fn grade_alpha(self, progress: f64) -> f64 {
        opacity(progress) * self.feedback.factor(Adjustment::GradeOpacity)
    }

    /// How the current playfield displays grades.
    pub fn placement(self, ring: bool) -> GradePosition {
        if !self.hud {
            GradePosition::Hidden
        } else if ring {
            self.ring_grade
        } else {
            self.line_grade
        }
    }

    /// Apply the threshold for the judged part before formatting its label.
    pub fn shows_ring(self, family: Family, grade: Grade) -> bool {
        let filter = match family {
            Family::Key => self.note_filter,
            Family::Touch => self.touch_filter,
            Family::Slide => self.slide_filter,
            Family::Break => self.break_filter,
        };
        ring_accepts(filter, grade)
    }

    /// Use the direction supplied by the judge. Autoplay has no early or late input.
    pub fn timing(self, family: Family, grade: Grade, direction: Option<Timing>) -> Option<Timing> {
        let filter = if family == Family::Break {
            self.break_fast_late
        } else {
            self.fast_late
        };
        direction.filter(|_| ring_accepts(filter, grade))
    }

    /// Falling judgments use a separate grade scale and have no Critical Perfect or Great.
    pub fn shows_line(self, grade: LineGrade) -> bool {
        match self.line_filter {
            LineFilter::All => true,
            LineFilter::BelowPerfect => grade != LineGrade::Perfect,
            LineFilter::BelowGood => matches!(grade, LineGrade::Bad | LineGrade::Miss),
            LineFilter::Miss => grade == LineGrade::Miss,
            LineFilter::Off => false,
        }
    }

    pub(crate) fn accepts(self, mark: &Mark) -> bool {
        (!mark.is_press || self.hold_label == HoldLabel::Both) && self.shows_ring(mark.family, Grade::CriticalPerfect)
    }

    pub(crate) fn award(self, mark: Mark) -> Award {
        mark.award(
            self.perfect_label == PerfectLabel::Critical,
            self.break_label == BreakLabel::Score,
        )
    }
}

fn ring_accepts(filter: RingFilter, grade: Grade) -> bool {
    match filter {
        RingFilter::All => true,
        RingFilter::BelowCp => grade != Grade::CriticalPerfect,
        RingFilter::BelowPerfect => !matches!(grade, Grade::CriticalPerfect | Grade::Perfect2 | Grade::Perfect3),
        RingFilter::BelowGreat => matches!(grade, Grade::Good | Grade::Miss),
        RingFilter::Miss => grade == Grade::Miss,
        RingFilter::Off => false,
    }
}

/// Shared lifetime of the default label, in real seconds.
pub const LABEL_SECONDS: f64 = 0.42;

/// The current grade next to a combo, positioned by the host's own HUD.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ComboGrade {
    /// The earned grade or the optional Break score.
    pub text: String,
    /// Fade with song time so pausing also pauses the grade.
    pub opacity: f64,
    /// Multiplier on the host's usual combo label font.
    pub scale: f64,
    /// Optional skin layers. Always keep the underlying text available to assistive technology.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub art: Option<ComboArt>,
}

/// Skin atlas quads around the center of a combo label, measured in host font sizes.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ComboArt {
    /// The smallest symmetric box covering the base and any highlight.
    pub size: [f32; 2],
    /// Quad data in the same format as [`urg_renderer::batch::Batch::data`], before the HUD's own fade.
    pub layers: Vec<[f32; urg_renderer::batch::STRIDE]>,
}

pub(crate) fn opacity(progress: f64) -> f64 {
    ((1.0 - progress) / 0.42).clamp(0.0, 1.0)
}

/// Independent positions whose labels can overlap in time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Landing {
    /// A key, including the endpoint of a slide track.
    Key(Key),
    /// A Touch or Touch Hold zone.
    Touch(TouchArea),
}

impl Landing {
    /// The impact point in normalized ring coordinates.
    pub fn point(self) -> Point {
        match self {
            Self::Key(key) => key_position(key),
            Self::Touch(area) => touch_center(area),
        }
    }
}

/// A separately filterable type of grade text. Break takes precedence over the gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Family {
    /// A Tap, a Hold or the head of a Slide.
    Key,
    /// A Touch or Touch Hold.
    Touch,
    /// A completed path, independent of its head.
    Slide,
    /// A Break, including Break heads and paths.
    Break,
}

/// One possible display event for a real (non-fake) part of an automatic ring demonstration.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    /// Original ring note ID. Several tracks may belong to this note.
    pub id: ObjectId,
    /// The key or Touch area to update.
    pub landing: Landing,
    /// The grade filter applicable to this event.
    pub family: Family,
    /// When the animation should restart, in song seconds.
    pub at: f64,
    /// A Hold press can have its own text but never earns an extra judgment.
    pub is_press: bool,
    /// Which part of the note triggered this event.
    pub part: Part,
}

/// Keep the earned points typed until drawing. The displayed word may be shorter than the grade.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Award {
    Word { critical: bool, shine: bool },
    Points(u64),
}

impl Award {
    pub fn plain(critical: bool) -> Self {
        Self::Word { critical, shine: false }
    }

    pub fn text(self) -> String {
        match self {
            Self::Points(points) => points.to_string(),
            Self::Word { critical: true, .. } => "CRITICAL PERFECT".to_owned(),
            Self::Word { critical: false, .. } => "PERFECT".to_owned(),
        }
    }
}

impl Mark {
    /// Automatic play always earns Critical Perfect. Its shorter presentation and a Break's
    /// earned points are display choices, and never change the result stored in the demo.
    pub fn text(self, critical: bool, break_score: bool) -> String {
        self.award(critical, break_score).text()
    }

    fn award(self, critical: bool, break_score: bool) -> Award {
        let shine = self.family == Family::Break && !self.is_press;
        if shine && break_score {
            Award::Points(Kind::Break.judgment_points(Grade::CriticalPerfect))
        } else {
            Award::Word { critical, shine }
        }
    }
}

/// Chronological display events for a prepared ring layout. Empty for a falling preview.
#[derive(Debug, Default)]
pub struct RingMarks(Vec<Mark>);

impl RingMarks {
    pub(crate) fn prepare(chart: &Chart, demo: &Demo) -> Self {
        let Some(ring) = &chart.ring else {
            return Self::default();
        };
        let notes: HashMap<_, _> = ring.notes.iter().map(|note| (note.id, &note.kind)).collect();
        let mut marks = Vec::with_capacity(demo.hits().len());
        for hit in demo.hits() {
            let Target::Ring { part, kind } = hit.target else {
                continue;
            };
            let Some(note) = notes.get(&hit.id) else { continue };
            let landing = match (note, part) {
                (RingNoteKind::Tap { key, .. } | RingNoteKind::Hold { key, .. }, Part::Note)
                | (RingNoteKind::Slide { key, .. }, Part::Head) => Landing::Key(*key),
                (RingNoteKind::Touch { area, .. } | RingNoteKind::TouchHold { area, .. }, Part::Note) => {
                    Landing::Touch(*area)
                }
                (RingNoteKind::Slide { key, tracks, .. }, Part::Path(index)) => {
                    let end = tracks.get(index).and_then(|track| track.segments.last());
                    Landing::Key(end.map_or(*key, |segment| segment.end))
                }
                _ => continue,
            };
            let family = match (kind, part, landing) {
                (Kind::Break, _, _) => Family::Break,
                (_, Part::Path(_), _) => Family::Slide,
                (_, _, Landing::Touch(_)) => Family::Touch,
                _ => Family::Key,
            };
            let end = Mark {
                id: hit.id,
                landing,
                family,
                at: hit.at,
                is_press: false,
                part,
            };
            if part == Part::Note && hit.start < hit.at {
                marks.push(Mark {
                    at: hit.start,
                    is_press: true,
                    ..end
                });
            }
            marks.push(end);
        }
        // A simultaneous release and new press share a position. Keep the settlement on top.
        marks.sort_by(|a, b| a.at.total_cmp(&b.at).then(b.is_press.cmp(&a.is_press)));
        Self(marks)
    }

    /// Return all events, including Hold presses, in `(after, through]` in stable demo order.
    pub fn between(&self, after: f64, through: f64) -> &[Mark] {
        if !through.is_finite() || after.is_nan() || after >= through {
            return &[];
        }
        let rest = &self.0[self.0.partition_point(|mark| mark.at <= after)..];
        &rest[..rest.partition_point(|mark| mark.at <= through)]
    }

    /// Select the most recent eligible label at each landing, from oldest to newest. Filtering
    /// precedes replacement so an undisplayed press never erases the previous judgment.
    pub fn latest(&self, after: f64, through: f64, show: impl Fn(&Mark) -> bool) -> Vec<Mark> {
        let mut used = HashSet::new();
        let mut visible: Vec<_> = self
            .between(after, through)
            .iter()
            .rev()
            .filter(|mark| show(mark) && used.insert(mark.landing))
            .copied()
            .collect();
        visible.reverse();
        visible
    }
}
