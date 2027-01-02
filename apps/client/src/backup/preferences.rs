//! Cross-host preferences. Device-specific switches can be omitted when exporting from the other host.

use serde::{Deserialize, Serialize};
use urg_platform::graphics::VSync;

use crate::choices::CHOICES;

/// A vertical sync setting with the original on/off JSON representation for basic modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredSync", into = "StoredSync")]
pub struct VerticalSync(pub VSync);

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum StoredSync {
    Toggle(bool),
    Mode(VSync),
}

impl From<StoredSync> for VerticalSync {
    fn from(value: StoredSync) -> Self {
        Self(match value {
            StoredSync::Toggle(true) => VSync::On,
            StoredSync::Toggle(false) => VSync::Off,
            StoredSync::Mode(mode) => mode,
        })
    }
}

impl From<VerticalSync> for StoredSync {
    fn from(value: VerticalSync) -> Self {
        match value.0 {
            VSync::On => Self::Toggle(true),
            VSync::Off => Self::Toggle(false),
            mode => Self::Mode(mode),
        }
    }
}

/// Portable settings for the two player hosts. Volumes are percentages. The backup header versions this schema.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Preferences {
    /// Interface locale.
    pub lang: String,
    /// Color scheme.
    pub theme: String,
    /// Default mapping policy, when set by the host.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub strategy: Option<String>,
    /// Independent playback speed.
    pub rate: f64,
    /// The judgment-line view's note speed multiplier (D813).
    pub scroll: f64,
    /// The ring's tap speed, as MajdataPlay's setting (D813). Older backups leave it out.
    #[serde(default, rename = "ringSpeed", skip_serializing_if = "Option::is_none")]
    pub ring_speed: Option<f64>,
    /// The ring's touch speed, as MajdataPlay's setting (D813). Older backups leave it out.
    #[serde(default, rename = "touchSpeed", skip_serializing_if = "Option::is_none")]
    pub touch_speed: Option<f64>,
    /// Growth of approaching ring heads. Older backups leave this choice alone.
    #[serde(default, rename = "appearRate", skip_serializing_if = "Option::is_none")]
    pub appear_rate: Option<f64>,
    /// Signed Slide arrow fade-in offset in milliseconds.
    #[serde(default, rename = "slideFadeMs", skip_serializing_if = "Option::is_none")]
    pub slide_fade_ms: Option<i16>,
    /// Timeline step unit.
    pub unit: String,
    /// Music gain.
    pub music: f64,
    /// Optional so restoring a backup from before loudness matching keeps the device's choice.
    #[serde(default, rename = "normalizeMusic", skip_serializing_if = "Option::is_none")]
    pub normalize_music: Option<bool>,
    /// Hit sound gain.
    pub hits: f64,
    /// Relative levels by action. Older backups keep the receiving device's existing mix.
    #[serde(default, rename = "hitLevels", skip_serializing_if = "Option::is_none")]
    pub hit_levels: Option<urg_library::local::HitLevels>,
    /// Timing guide gain.
    pub guide: f64,
    /// Keep pitch while changing speed.
    pub pitch: bool,
    /// Apply a speed multiplier with pitch following speed. Older backups always play at the base rate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub nightcore: Option<bool>,
    /// Visual offset in milliseconds.
    pub offset: i32,
    /// Background brightness in percent.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub brightness: Option<f64>,
    /// Play the automatic demo.
    pub auto: bool,
    /// Render hit effects.
    pub effects: bool,
    /// Play authored screen effects. Absent in backups with a combined effect switch.
    #[serde(default, rename = "screenEffects", skip_serializing_if = "Option::is_none")]
    pub screen_effects: Option<bool>,
    /// Render simulated contacts.
    pub contacts: bool,
    /// Display automatic performance.
    pub hud: bool,
    /// Show the waveform.
    pub wave: bool,
    /// Show note density.
    pub density: bool,
    /// Frame limit, or zero to follow the display.
    pub fps: u32,
    /// Show the performance monitor.
    pub monitor: bool,
    /// Desktop vertical synchronization.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vsync: Option<VerticalSync>,
    /// Prefer the browser's compatibility renderer.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub compatibility: Option<bool>,
    /// Hide controls while playing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hide: Option<bool>,
    /// Show live pointer contacts over the playfield, independent of auto play.
    #[serde(default, rename = "inputMarkers", skip_serializing_if = "Option::is_none")]
    pub input_markers: Option<bool>,
    /// Require a second tap or click to pause the player.
    #[serde(default, rename = "doublePause", skip_serializing_if = "Option::is_none")]
    pub double_pause: Option<bool>,
    /// Suppress motion in the application UI, independently of chart effects.
    #[serde(default, rename = "reduceMotion", skip_serializing_if = "Option::is_none")]
    pub reduce_motion: Option<bool>,
    /// Draw falling Touch notes on the judgment line. Older backups leave it out.
    #[serde(default, rename = "touchLine", skip_serializing_if = "Option::is_none")]
    pub touch_line: Option<bool>,
    /// Turn falling Break taps and Slide heads into Flicks.
    #[serde(default, rename = "breakFlick", skip_serializing_if = "Option::is_none")]
    pub break_flick: Option<bool>,
    /// Mark ring notes and Slide tracks as Breaks.
    #[serde(default, rename = "allBreak", skip_serializing_if = "Option::is_none")]
    pub all_break: Option<bool>,
    /// Mark ring notes and Slide heads as EX.
    #[serde(default, rename = "allEx", skip_serializing_if = "Option::is_none")]
    pub all_ex: Option<bool>,
    /// Replace presses and holds on ring keys with Touches.
    #[serde(default, rename = "allTouch", skip_serializing_if = "Option::is_none")]
    pub all_touch: Option<bool>,
    /// Which tap replaces each falling Flick in the ring preview.
    #[serde(default, rename = "ringFlicks", skip_serializing_if = "Option::is_none")]
    pub ring_flicks: Option<urg_library::local::RingFlicks>,
    /// How consecutive falling Drags appear in the ring preview.
    #[serde(default, rename = "ringDrags", skip_serializing_if = "Option::is_none")]
    pub ring_drags: Option<urg_library::local::RingDrags>,
    /// Where the ring preview samples the position of a note on a moving line.
    #[serde(default, rename = "ringLanes", skip_serializing_if = "Option::is_none")]
    pub ring_lanes: Option<urg_library::local::RingLanes>,
    /// How a ring slide appears in the falling preview.
    #[serde(default, rename = "slideStyle", skip_serializing_if = "Option::is_none")]
    pub slide_style: Option<urg_library::local::SlideStyle>,
    /// Replace a whole falling path, keeping its head.
    #[serde(default, rename = "pathFlick", skip_serializing_if = "Option::is_none")]
    pub path_flick: Option<urg_library::local::PathFlick>,
    /// Replace only part of an independent Drag sequence.
    #[serde(default, rename = "dragFlick", skip_serializing_if = "Option::is_none")]
    pub drag_flick: Option<urg_library::local::DragFlick>,
    /// Where ring judgments appear.
    #[serde(default, rename = "ringGrade", skip_serializing_if = "Option::is_none")]
    pub ring_grade: Option<urg_library::local::GradePosition>,
    /// Where falling judgments appear.
    #[serde(default, rename = "lineGrade", skip_serializing_if = "Option::is_none")]
    pub line_grade: Option<urg_library::local::GradePosition>,
    /// How to label a Critical Perfect on the ring.
    #[serde(default, rename = "perfectLabel", skip_serializing_if = "Option::is_none")]
    pub perfect_label: Option<urg_library::local::PerfectLabel>,
    /// What to show when a Break scores.
    #[serde(default, rename = "breakLabel", skip_serializing_if = "Option::is_none")]
    pub break_label: Option<urg_library::local::BreakLabel>,
    /// Whether to label the start of a ring Hold.
    #[serde(default, rename = "holdLabel", skip_serializing_if = "Option::is_none")]
    pub hold_label: Option<urg_library::local::HoldLabel>,
    /// Which regular ring grades to show.
    #[serde(default, rename = "noteFilter", skip_serializing_if = "Option::is_none")]
    pub note_filter: Option<urg_library::local::RingFilter>,
    /// Which Touch grades to show.
    #[serde(default, rename = "touchFilter", skip_serializing_if = "Option::is_none")]
    pub touch_filter: Option<urg_library::local::RingFilter>,
    /// Which path grades to show.
    #[serde(default, rename = "slideFilter", skip_serializing_if = "Option::is_none")]
    pub slide_filter: Option<urg_library::local::RingFilter>,
    /// Which Break grades to show.
    #[serde(default, rename = "breakFilter", skip_serializing_if = "Option::is_none")]
    pub break_filter: Option<urg_library::local::RingFilter>,
    /// When to show a real timing direction on non-Break hits.
    #[serde(default, rename = "fastLate", skip_serializing_if = "Option::is_none")]
    pub fast_late: Option<urg_library::local::RingFilter>,
    /// When to show a real timing direction on Break hits.
    #[serde(default, rename = "breakFastLate", skip_serializing_if = "Option::is_none")]
    pub break_fast_late: Option<urg_library::local::RingFilter>,
    /// Which falling grades to show.
    #[serde(default, rename = "lineFilter", skip_serializing_if = "Option::is_none")]
    pub line_filter: Option<urg_library::local::LineFilter>,
    /// Visibility as falling notes approach their onset.
    #[serde(default, rename = "lineFade", skip_serializing_if = "Option::is_none")]
    pub line_fade: Option<urg_library::local::LineFade>,
    /// Areas that pulse when a simulated finger enters.
    #[serde(default, rename = "areaFeedback", skip_serializing_if = "Option::is_none")]
    pub area_feedback: Option<urg_library::local::AreaFeedback>,
    /// Whether to draw the simulated contact radius and samples.
    #[serde(default, rename = "touchRadius", skip_serializing_if = "Option::is_none")]
    pub touch_radius: Option<urg_library::local::TouchRadius>,
    /// Color scheme of the ring touch map.
    #[serde(default, rename = "sensorStyle", skip_serializing_if = "Option::is_none")]
    pub sensor_style: Option<urg_library::local::SensorStyle>,
    /// Main ring reading in the score area.
    #[serde(default, rename = "ringPrimary", skip_serializing_if = "Option::is_none")]
    pub ring_primary: Option<urg_library::local::RingMeter>,
    /// Optional second ring reading in the score area.
    #[serde(default, rename = "ringSecondary", skip_serializing_if = "Option::is_none")]
    pub ring_secondary: Option<urg_library::local::RingMeter>,
    /// Reading behind the notes in the middle of the ring.
    #[serde(default, rename = "ringCenter", skip_serializing_if = "Option::is_none")]
    pub ring_center: Option<urg_library::local::RingMeter>,
    /// Arrow placement at joints on a chained ring Slide.
    #[serde(default, rename = "slideSpacing", skip_serializing_if = "Option::is_none")]
    pub slide_spacing: Option<urg_library::local::SlideSpacing>,
    /// Fallback color of a plain judgment line.
    #[serde(default, rename = "lineIndicator", skip_serializing_if = "Option::is_none")]
    pub line_indicator: Option<urg_library::local::LineIndicator>,
    /// Signed rotation in steps of one ring key.
    #[serde(default, rename = "ringRotation", skip_serializing_if = "Option::is_none")]
    pub ring_rotation: Option<urg_library::local::RingRotation>,
    /// Axes to reflect before turning ring keys.
    #[serde(default, rename = "ringMirror", skip_serializing_if = "Option::is_none")]
    pub ring_mirror: Option<urg_library::local::Mirror>,
    /// Axes to reflect in the falling playfield.
    #[serde(default, rename = "lineMirror", skip_serializing_if = "Option::is_none")]
    pub line_mirror: Option<urg_library::local::Mirror>,
    /// Aspect of the native falling canvas.
    #[serde(default, rename = "lineAspect", skip_serializing_if = "Option::is_none")]
    pub line_aspect: Option<urg_library::local::LineAspect>,
    /// Blur strength of the static background image.
    #[serde(default, rename = "coverBlur", skip_serializing_if = "Option::is_none")]
    pub cover_blur: Option<urg_library::local::CoverBlur>,
    /// Placement of key grades near the rim, in percent. Zero hides them.
    #[serde(default, rename = "outerDistance", skip_serializing_if = "Option::is_none")]
    pub outer_distance: Option<u8>,
    /// Placement of Touch grades, in percent. Zero hides them.
    #[serde(default, rename = "innerDistance", skip_serializing_if = "Option::is_none")]
    pub inner_distance: Option<u8>,
    /// Ring grade and impact adjustments. Missing groups leave the local settings alone.
    #[serde(default, rename = "ringFeedback", skip_serializing_if = "Option::is_none")]
    pub ring_feedback: Option<urg_library::local::Feedback>,
    /// Falling grade and impact adjustments.
    #[serde(default, rename = "lineFeedback", skip_serializing_if = "Option::is_none")]
    pub line_feedback: Option<urg_library::local::Feedback>,
    /// Where the user moved the parts of the HUD (D819). Older backups leave it out.
    #[serde(default, rename = "hudLayout", skip_serializing_if = "Option::is_none")]
    pub hud_layout: Option<crate::hud::HudLayout>,
}

impl Preferences {
    /// Check the control choices, gains and offset before using the preferences on either device.
    pub fn valid(&self) -> bool {
        let percent = |value: f64| (0.0..=100.0).contains(&value);
        matches!(self.lang.as_str(), "zh-CN" | "en")
            && matches!(self.theme.as_str(), "dark" | "light")
            && matches!(self.unit.as_str(), "seconds" | "beats" | "measures" | "frames")
            && matches!(
                self.strategy.as_deref(),
                None | Some("best_effort" | "gameplay" | "presentation")
            )
            && CHOICES.rate.contains(self.rate)
            && CHOICES.scroll.contains(self.scroll)
            && self.appear_rate.is_none_or(|v| CHOICES.appear_rate.contains(v))
            && self
                .slide_fade_ms
                .is_none_or(|v| CHOICES.slide_fade_ms.contains(f64::from(v)))
            && [self.ring_speed, self.touch_speed]
                .into_iter()
                .all(|speed| speed.is_none_or(|speed| CHOICES.ring_speed.contains(speed)))
            && CHOICES.fps.contains(&self.fps)
            && (-CHOICES.offset_limit_ms..=CHOICES.offset_limit_ms).contains(&self.offset)
            && [self.music, self.hits, self.guide].into_iter().all(percent)
            && self.brightness.is_none_or(percent)
            && self.outer_distance.is_none_or(|value| value <= 100)
            && self.inner_distance.is_none_or(|value| value <= 100)
            && self.ring_feedback.is_none_or(|value| value.valid_for(true))
            && self.line_feedback.is_none_or(|value| value.valid_for(false))
            && self.hud_layout.is_none_or(|layout| layout == layout.checked())
    }
}
