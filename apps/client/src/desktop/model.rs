//! Desktop state transitions. Window events and clickable controls use the same operations.

mod layout;
mod loading;
mod memory;
mod menu;
mod monitor;
#[cfg(all(test, target_os = "linux"))]
mod recovery;
mod speed;

use loading::MusicLoading;
pub use memory::FrameMemory;
pub use menu::{Menu, NONE, rate_label};
pub use monitor::{FrameAudio, StageTime};
pub use speed::{Speed, SpeedEdit};

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use image::RgbaImage;
use urg_audio::speed::Pitch;
use urg_client::audio::{Controls, Output, OutputInterrupted, OutputKey, OutputRoute, Plan, Track};
use urg_client::backup::VerticalSync;
use urg_client::choices::CHOICES;
use urg_client::diagnostics::Event;
use urg_client::performance::sync::{SyncHistory, SyncReport};
use urg_client::performance::{FrameMeter, FrameReport};
use urg_client::stage::Layers;
use urg_library::local::Package;
use urg_platform::graphics::VSync;
use urg_playback::{SAME_BOOKMARK, Unit};

use crate::backups::{Backups, Command as Backup, Task as BackupTask};
use crate::calibrate::{Calibration, Command as Calibrate};
use crate::convert::{Choice, Command, Done, Section, Studio, Task as Conversion};
use crate::diagnostics::{Command as Log, Viewer};
use crate::gpu::{Backend, Selection};
use crate::library::{Command as Browse, Event as LibraryEvent, Library, Task as LibraryTask};
use crate::outputs::{Outputs, latency_text};
use crate::profile::Profile;
use crate::profile::offsets::OutputOffsets;
use crate::song::{Artwork, Input, Song, sample_cover};
use crate::{Field, Language, Options, Sample};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    Library,
    Player,
    Convert,
    Settings,
    Outputs,
    Device(OutputKey),
    Backups,
    Calibration,
    Sync,
    Diagnostics,
}

/// The quick view panel and the full settings page share their preview sections.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsSection {
    General,
    Audio,
    Graphics,
    View(urg_client::choices::ViewSection),
    Skins,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Setting {
    Language,
    Theme,
    Auto,
    Pitch,
    Nightcore,
    Music,
    ChartMusic,
    NormalizeMusic,
    Hits,
    HitLevel(urg_library::local::HitGroup),
    Guide,
    OutputDevice,
    MusicLoading,
    MusicCache,
    CalibrationTarget,
    Offset,
    ChartOffset,
    FrameRate,
    Vsync,
    Renderer,
    Compatibility,
    Monitor,
    Effects,
    ScreenEffects,
    Trails,
    Hud,
    Video,
    SkipVideo,
    Brightness,
    Wave,
    Density,
    NoteSpeed,
    RingSpeed,
    TouchSpeed,
    AppearRate,
    SlideFadeMs,
    TouchLine,
    BreakFlick,
    AllBreak,
    AllEx,
    AllTouch,
    RingFlicks,
    RingDrags,
    RingLanes,
    RingRotation,
    RingMirror,
    SlideStyle,
    PathFlick,
    DragFlick,
    RingGrade,
    LineGrade,
    PerfectLabel,
    BreakLabel,
    HoldLabel,
    NoteFilter,
    TouchFilter,
    SlideFilter,
    BreakFilter,
    FastLate,
    BreakFastLate,
    LineFilter,
    LineFade,
    AreaFeedback,
    TouchRadius,
    SensorStyle,
    RingPrimary,
    RingSecondary,
    RingCenter,
    SlideSpacing,
    LineIndicator,
    LineMirror,
    LineAspect,
    CoverBlur,
    OuterDistance,
    InnerDistance,
    Feedback {
        ring: bool,
        key: urg_library::local::Adjustment,
    },
    /// Hide the controls a moment into playback, as the web player does (D831).
    Hide,
    /// Show live pointer contacts over the playfield, independent of auto play.
    InputMarkers,
    /// Require a second pointer activation to pause during playback.
    DoublePause,
    /// Snap UI transitions to the final state without changing chart effects.
    ReduceMotion,
    /// The timeline zoom, as a list in the View options panel. The zoom button and Z step through it instead.
    Zoom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    Page(Page),
    Convert(Command),
    Backup(Backup),
    Calibrate(Calibrate),
    EnableMonitor,
    CopySync,
    ExportSync,
    ClearSync,
    Log(Log),
    Open,
    OpenPreview,
    DismissNotice,
    /// Start or end moving the parts of the HUD (D819).
    EditLayout,
    /// Put every part of the HUD back where the player lays it out (D819).
    ResetLayout,
    /// A part of the HUD that the layout editor drags (D819).
    MovePart(urg_client::hud::Part),
    Browse(Browse),
    Favorite,
    Toggle,
    Resume,
    Start,
    End,
    Step(i32),
    Frame(i32),
    Seek,
    Unit,
    Speed,
    Scroll,
    /// Open the slider and the typed value of the current view's note speed above its button (D813).
    SpeedPopup,
    /// Type a note speed (D813).
    EditSpeed(Speed),
    /// Set a note speed from a share of its slider (D813).
    SlideSpeed(Speed),
    Loop,
    Mark,
    NextMark,
    Zoom,
    Switch(Field),
    Difficulty,
    Fullscreen,
    Adjust(Setting),
    /// Toggle an independent value for one setting of the selected difficulty.
    Scope(Setting),
    ResetChartOffset,
    ResetChartMusic,
    ResetOutputOffset,
    RefreshOutputs,
    SelectOutput(Option<OutputKey>),
    Tune(crate::outputs::Control),
    ResetTuning,
    TestOutput(OutputKey),
    StopOutputTest,
    /// Apply a choice of the open drop-down list.
    Pick(usize),
    /// Close the drop-down list.
    CloseMenu,
    /// Show or hide the list of keyboard shortcuts over the player (D823).
    Shortcuts,
    /// Show or hide a panel of settings over the player, as the web player's buttons open them (D826).
    Popup(Popup),
    /// Choose a destination in the compact settings header.
    Sections,
    /// Direct link in the wide settings sidebar.
    JumpTo(SettingsSection),
    Skin(crate::skins::Command),
    MenuPage(isize),
}

/// A panel of settings over the player (D826), with the same rows in the same order as the web player's panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Popup {
    /// Mixer & sync: the volumes, the pitch and the visual offsets.
    Mixer,
    /// View options: what the stage shows and how fast the notes move.
    View,
    /// Install and compose local play skins over the active preview.
    Skins,
}

pub fn offset_at(fraction: f64) -> i32 {
    let limit = CHOICES.offset_limit_ms;
    (fraction.clamp(0.0, 1.0) * f64::from(2 * limit)).round() as i32 - limit
}

pub fn music_offset_at(fraction: f64) -> i8 {
    ((fraction.clamp(0.0, 1.0) * 200.0).round() as i16 - 100) as i8
}

/// A chart may trim the music, but a muted profile must stay silent.
pub fn adjusted_music(music: f32, offset: i8) -> f32 {
    if music > 0.0 {
        (music + f32::from(offset) / 100.0).clamp(0.0, 1.0)
    } else {
        0.0
    }
}

pub const UNITS: [Unit; 4] = [
    Unit::Seconds,
    Unit::Beats,
    Unit::Measures,
    Unit::Frames { per_second: 60 },
];

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Settings {
    pub language: Language,
    pub light: bool,
    pub controls: Controls,
    pub normalize_music: bool,
    #[serde(skip_serializing_if = "urg_library::local::HitLevels::is_empty")]
    pub hit_levels: urg_library::local::HitLevels,
    pub offset_ms: i32,
    #[serde(skip_serializing_if = "OutputOffsets::is_default")]
    pub outputs: OutputOffsets,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub preferred_output: Option<OutputKey>,
    #[serde(skip_serializing_if = "MusicLoading::is_default")]
    pub music_loading: MusicLoading,
    pub auto: bool,
    pub hud: bool,
    pub video: bool,
    pub brightness: f64,
    pub layers: Layers,
    /// Store only a difference from the old combined switch. Snapshots of both values travel in backups.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub screen_effects: Option<bool>,
    pub wave: bool,
    pub density: bool,
    pub unit: usize,
    /// Base speed before Nightcore. Never save a multiplied or clamped result as a preference.
    pub rate: f64,
    pub nightcore: bool,
    /// The judgment-line view's note speed multiplier (D813).
    pub scroll: f64,
    /// The ring's tap and touch speeds, as MajdataPlay's settings (D813).
    pub ring_speed: f64,
    pub touch_speed: f64,
    pub appear_rate: f64,
    pub slide_fade_ms: i16,
    pub fps: u32,
    pub vsync: VerticalSync,
    pub renderer: Backend,
    pub compatibility: bool,
    pub monitor: bool,
    /// Approximated falling views put hovering Touches on the judgment line (D800).
    pub touch_line: bool,
    pub break_flick: bool,
    pub all_break: bool,
    pub all_ex: bool,
    pub all_touch: bool,
    pub ring_flicks: urg_library::local::RingFlicks,
    pub ring_drags: urg_library::local::RingDrags,
    pub ring_lanes: urg_library::local::RingLanes,
    pub ring_rotation: urg_library::local::RingRotation,
    pub ring_mirror: urg_library::local::Mirror,
    pub slide_style: urg_library::local::SlideStyle,
    pub path_flick: urg_library::local::PathFlick,
    pub drag_flick: urg_library::local::DragFlick,
    pub ring_grade: urg_library::local::GradePosition,
    pub line_grade: urg_library::local::GradePosition,
    pub perfect_label: urg_library::local::PerfectLabel,
    pub break_label: urg_library::local::BreakLabel,
    pub hold_label: urg_library::local::HoldLabel,
    pub note_filter: urg_library::local::RingFilter,
    pub touch_filter: urg_library::local::RingFilter,
    pub slide_filter: urg_library::local::RingFilter,
    pub break_filter: urg_library::local::RingFilter,
    pub fast_late: urg_library::local::RingFilter,
    pub break_fast_late: urg_library::local::RingFilter,
    pub line_filter: urg_library::local::LineFilter,
    pub line_fade: urg_library::local::LineFade,
    pub area_feedback: urg_library::local::AreaFeedback,
    pub touch_radius: urg_library::local::TouchRadius,
    pub sensor_style: urg_library::local::SensorStyle,
    pub ring_primary: urg_library::local::RingMeter,
    pub ring_secondary: urg_library::local::RingMeter,
    pub ring_center: urg_library::local::RingMeter,
    pub slide_spacing: urg_library::local::SlideSpacing,
    pub line_indicator: urg_library::local::LineIndicator,
    pub line_mirror: urg_library::local::Mirror,
    pub line_aspect: urg_library::local::LineAspect,
    pub cover_blur: urg_library::local::CoverBlur,
    pub outer_distance: u8,
    pub inner_distance: u8,
    pub ring_feedback: urg_library::local::Feedback,
    pub line_feedback: urg_library::local::Feedback,
    /// Hide the controls a moment into playback until the pointer moves or a key is pressed (D831).
    pub hide: bool,
    pub input_markers: bool,
    pub double_pause: bool,
    pub reduce_motion: bool,
    /// Where the user moved the parts of the HUD (D819).
    #[serde(skip_serializing_if = "urg_client::hud::HudLayout::is_default")]
    pub hud_layout: urg_client::hud::HudLayout,
}

impl Default for Settings {
    fn default() -> Self {
        let language = if sys_locale::get_locale().is_some_and(|locale| locale.starts_with("zh")) {
            Language::Chinese
        } else {
            Language::English
        };
        Self {
            language,
            light: false,
            controls: Controls::default(),
            normalize_music: false,
            offset_ms: 0,
            outputs: OutputOffsets::default(),
            preferred_output: None,
            music_loading: MusicLoading::default(),
            auto: true,
            hud: true,
            video: true,
            brightness: f64::from(CHOICES.background_percent),
            layers: Layers::default(),
            screen_effects: None,
            wave: true,
            density: true,
            unit: 0,
            rate: 1.0,
            nightcore: false,
            scroll: CHOICES.scroll.default,
            ring_speed: CHOICES.ring_speed.default,
            touch_speed: CHOICES.ring_speed.default,
            appear_rate: CHOICES.appear_rate.default,
            slide_fade_ms: CHOICES.slide_fade_ms.default as i16,
            fps: 0,
            vsync: VerticalSync::default(),
            renderer: Backend::Auto,
            compatibility: false,
            monitor: false,
            touch_line: false,
            break_flick: false,
            all_break: false,
            all_ex: false,
            all_touch: false,
            ring_flicks: CHOICES.ring_flicks[0].id,
            ring_drags: CHOICES.ring_drags[0].id,
            ring_lanes: CHOICES.ring_lanes[0].id,
            ring_rotation: CHOICES.ring_rotation[0].id,
            ring_mirror: CHOICES.mirror[0].id,
            slide_style: CHOICES.slide_style[0].id,
            path_flick: CHOICES.path_flick[0].id,
            drag_flick: CHOICES.drag_flick[0].id,
            ring_grade: CHOICES.ring_grade[0].id,
            line_grade: CHOICES.line_grade[0].id,
            perfect_label: CHOICES.perfect_label[0].id,
            break_label: CHOICES.break_label[0].id,
            hold_label: CHOICES.hold_label[0].id,
            note_filter: CHOICES.ring_filter[0].id,
            touch_filter: CHOICES.ring_filter[0].id,
            slide_filter: CHOICES.ring_filter[0].id,
            break_filter: CHOICES.ring_filter[0].id,
            fast_late: CHOICES.timing_default,
            break_fast_late: CHOICES.timing_default,
            line_filter: CHOICES.line_filter[0].id,
            line_fade: CHOICES.line_fade[0].id,
            area_feedback: CHOICES.area_feedback[0].id,
            touch_radius: CHOICES.touch_radius[0].id,
            sensor_style: CHOICES.sensor_style[0].id,
            ring_primary: CHOICES.ring_meters[0].id,
            ring_secondary: CHOICES.ring_meters[1].id,
            ring_center: CHOICES.ring_meters[2].id,
            slide_spacing: CHOICES.slide_spacing[0].id,
            line_indicator: CHOICES.line_indicator[0].id,
            line_mirror: CHOICES.mirror[0].id,
            line_aspect: CHOICES.line_aspect[0].id,
            cover_blur: CHOICES.cover_blur[0].id,
            outer_distance: CHOICES.grade_distance,
            inner_distance: CHOICES.grade_distance,
            ring_feedback: Default::default(),
            hit_levels: Default::default(),
            line_feedback: Default::default(),
            hide: false,
            input_markers: false,
            double_pause: false,
            reduce_motion: false,
            hud_layout: urg_client::hud::HudLayout::default(),
        }
    }
}

impl Settings {
    pub fn playback_rate(&self) -> f64 {
        CHOICES.playback_rate(self.rate, self.nightcore)
    }

    pub fn playback_controls(&self) -> Controls {
        let mut controls = self.controls;
        if self.nightcore {
            controls.pitch = Pitch::FollowSpeed;
        }
        controls
    }

    pub fn grade_style(self, ring: bool) -> urg_client::grades::GradeStyle {
        let mut feedback = if ring { self.ring_feedback } else { self.line_feedback };
        if !ring && self.slide_preview() == urg_client::SlidePreview::Original {
            // Original Slides keep the ring-only appearance settings over falling lanes.
            feedback.tap_size = self.ring_feedback.tap_size;
            feedback.slide_size = self.ring_feedback.slide_size;
            feedback.star_rotation = self.ring_feedback.star_rotation;
        }
        urg_client::grades::GradeStyle {
            hud: self.hud,
            ring_grade: self.ring_grade,
            line_grade: self.line_grade,
            perfect_label: self.perfect_label,
            break_label: self.break_label,
            hold_label: self.hold_label,
            note_filter: self.note_filter,
            touch_filter: self.touch_filter,
            slide_filter: self.slide_filter,
            break_filter: self.break_filter,
            fast_late: self.fast_late,
            break_fast_late: self.break_fast_late,
            line_filter: self.line_filter,
            line_fade: self.line_fade,
            area_feedback: self.area_feedback,
            touch_radius: self.touch_radius,
            sensor_style: self.sensor_style,
            ring_primary: self.ring_primary,
            ring_secondary: self.ring_secondary,
            ring_center: self.ring_center,
            slide_spacing: self.slide_spacing,
            line_indicator: self.line_indicator,
            line_mirror: self.line_mirror,
            line_aspect: self.line_aspect,
            outer_distance: self.outer_distance,
            inner_distance: self.inner_distance,
            appear_rate: Some(self.appear_rate),
            slide_fade_ms: Some(self.slide_fade_ms),
            feedback,
        }
    }

    pub fn slide_preview(self) -> urg_client::SlidePreview {
        urg_client::SlidePreview::resolve(self.slide_style, self.path_flick)
    }

    pub fn layout_choices(self) -> urg_client::PreviewLayout {
        // A Touch stays where it is and its corners close in on it, a firework shows as rainbow lines through it
        // (D806), and a mine shows as a gray note that is never judged (D828).
        let mut options = urg_converter::Options {
            lanes: match self.ring_lanes {
                urg_library::local::RingLanes::Screen => urg_converter::LaneSource::Screen,
                urg_library::local::RingLanes::Line => urg_converter::LaneSource::Line,
            },
            touches: urg_converter::TouchLayout::Converge,
            fireworks: urg_converter::FireworkLayout::Lines,
            mines: urg_converter::MineLayout::Fake,
            ..urg_converter::Options::default()
        };
        if self.slide_style == urg_library::local::SlideStyle::Independent {
            options.slide_flicks = match self.drag_flick {
                urg_library::local::DragFlick::None => urg_converter::SlideFlickLayout::None,
                urg_library::local::DragFlick::Head => urg_converter::SlideFlickLayout::Head,
                urg_library::local::DragFlick::End => urg_converter::SlideFlickLayout::End,
            };
        }
        if self.break_flick {
            options.breaks = urg_converter::BreakLayout::Flick;
        }
        if self.touch_line {
            options.touches = urg_converter::TouchLayout::Line;
        }
        let gestures = urg_client::map_ring_gestures(&mut options, Some(self.ring_flicks), Some(self.ring_drags));
        urg_client::PreviewLayout {
            mapping: options,
            slides: self.slide_preview(),
            gestures,
            mods: urg_client::NoteMods {
                all_break: self.all_break,
                all_ex: self.all_ex,
                all_touch: self.all_touch,
            },
            ring: urg_client::RingPreview {
                mirror: self.ring_mirror,
                rotation: self.ring_rotation,
            },
        }
    }

    pub fn video_enabled(self) -> bool {
        self.video && !self.compatibility && self.brightness > 0.0
    }

    pub fn screen_effects_enabled(self) -> bool {
        self.screen_effects.unwrap_or(self.layers.effects)
    }

    pub(super) fn set_effects(&mut self, hits: bool, screen: bool) {
        self.layers.effects = hits;
        self.screen_effects = (hits != screen).then_some(screen);
    }

    pub fn active_layers(self) -> Layers {
        Layers {
            effects: self.layers.effects && !self.compatibility,
            contacts: self.layers.contacts && !self.compatibility,
        }
    }

    pub fn valid(self) -> bool {
        let controls = self.controls;
        [controls.music, controls.hits, controls.guide]
            .into_iter()
            .all(|gain| (0.0..=1.0).contains(&gain))
            && matches!(controls.pitch, Pitch::Keep | Pitch::FollowSpeed)
            && (-CHOICES.offset_limit_ms..=CHOICES.offset_limit_ms).contains(&self.offset_ms)
            && self.outputs.valid()
            && self.music_loading.valid()
            && (0.0..=100.0).contains(&self.brightness)
            && self.outer_distance <= 100
            && self.inner_distance <= 100
            && self.ring_feedback.valid_for(true)
            && self.line_feedback.valid_for(false)
            && self.unit < UNITS.len()
            && CHOICES.rate.contains(self.rate)
            && CHOICES.scroll.contains(self.scroll)
            && CHOICES.ring_speed.contains(self.ring_speed)
            && CHOICES.ring_speed.contains(self.touch_speed)
            && CHOICES.appear_rate.contains(self.appear_rate)
            && CHOICES.slide_fade_ms.contains(f64::from(self.slide_fade_ms))
            && CHOICES.fps.contains(&self.fps)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Update {
    Idle,
    Changed,
    FileOpened,
    DifficultyOpened,
    OutputOpened,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoticeScope {
    General,
    Media,
    Output,
    LaneWidth,
}

/// A field or device change can dismiss its own notice before the timeout.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoticeExpiry {
    pub at: f64,
    scope: NoticeScope,
}

pub struct Model {
    pub profile: Profile,
    pub skins: crate::skins::Skins,
    pub session: crate::startup::Session,
    pub library: Library,
    pub backups: Backups,
    pub calibration: Calibration,
    pub outputs: Outputs,
    pub logs: Viewer,
    pub song: Option<Song>,
    progress_pending: bool,
    layout: layout::Layout,
    pub settings: Settings,
    pub page: Page,
    pub studio: Studio,
    explanations: BTreeMap<&'static str, &'static str>,
    pub artwork: Artwork,
    pub notice: Option<(String, NoticeExpiry)>,
    pub menu: Option<Menu>,
    /// A note speed being typed or slid (D813).
    pub speed_edit: Option<SpeedEdit>,
    // The choice a drop-down list applies through its button's action, instead of the next one.
    picked: Option<usize>,
    /// A typed music speed for the next `Action::Speed` (D814).
    typed_rate: Option<f64>,
    pub monitor: Option<FrameReport>,
    frame_meter: FrameMeter,
    pub sync_history: SyncHistory,
    pub sync_report: Option<SyncReport>,
    pub sync_audio: Option<FrameAudio>,
    pub sample_draw: bool,
    /// The parts of the HUD can be dragged (D819).
    pub editing_layout: bool,
    /// The list of keyboard shortcuts is open over the player (D823).
    pub shortcuts: bool,
    /// The panel of settings open over the player (D826).
    pub popup: Option<Popup>,
    /// When the controls last had to show, on [`Model::clock`]: input, a pause or an open panel (D831).
    pub controls_shown: f64,
    pub stage_draw: Option<crate::draw::StageDraw>,
    pub audio_reading: Option<FrameAudio>,
    pub memory_reading: Option<FrameMemory>,
    pub gpu_ms: Option<f64>,
    memory: memory::MemoryProbe,
    pub origin: Instant,
    pub zoom: f64,
    pub timeline: [f64; 2],
    pub backend: String,
    pub active_sync: Option<VSync>,
    pub settings_scroll: f32,
    /// How far the open panel over the player is scrolled, in pixels (D826).
    pub popup_scroll: f32,
    /// A jump is resolved at layout time, when the row heights and viewport are known.
    pub section_jump: Option<SettingsSection>,
    output: Option<Output>,
    // Kept only while visiting the output settings for the current song.
    device_track: Option<Track>,
    // Capture the old clock before a real short-period recovery replaces the stream.
    #[cfg(all(test, target_os = "linux"))]
    pub(super) buffer_retry: Option<(f64, urg_playback::Playhead)>,
    plan: Option<Plan>,
    scan_sync: bool,
    pub graphics: Selection,
}

impl Model {
    // Device-free tests always start with an isolated in-memory profile.
    #[cfg(test)]
    pub fn new(options: &Options) -> Result<Self> {
        Self::with_profile(options, Profile::temporary())
    }

    #[cfg(test)]
    pub fn load(options: &Options) -> Result<Self> {
        Self::with_profile(options, Profile::load(options))
    }

    pub(super) fn with_profile(options: &Options, mut profile: Profile) -> Result<Self> {
        let mut settings = profile.settings();
        if options.safe_mode {
            profile.protect_settings();
            settings.preferred_output = None;
            settings.music_loading = MusicLoading::default();
            settings.renderer = Backend::Auto;
            settings.vsync = VerticalSync(VSync::On);
            settings.compatibility = false;
            settings.video = false;
            settings.set_effects(false, false);
            settings.layers.contacts = false;
        }
        settings.language = options.language.unwrap_or(settings.language);
        settings.light |= options.light;
        settings.video &= !options.no_video;
        settings.compatibility |= options.compatibility;
        settings.renderer = options.renderer.unwrap_or(settings.renderer);
        let mut model = Self {
            library: Library::load(&profile)?,
            skins: crate::skins::Skins::open(&profile),
            session: crate::startup::Session::default(),
            backups: Backups::default(),
            calibration: Calibration::default(),
            logs: Viewer::default(),
            profile,
            song: None,
            progress_pending: false,
            layout: layout::Layout::default(),
            settings,
            page: Page::Library,
            studio: Studio::default(),
            explanations: serde_json::from_str(include_str!("../../../../assets/i18n/diagnostics.zh-CN.json"))?,
            artwork: Artwork::default(),
            notice: None,
            menu: None,
            speed_edit: None,
            picked: None,
            typed_rate: None,
            monitor: None,
            frame_meter: FrameMeter::default(),
            sync_history: SyncHistory::default(),
            sync_report: None,
            sync_audio: None,
            sample_draw: false,
            editing_layout: false,
            shortcuts: false,
            popup: None,
            controls_shown: 0.0,
            stage_draw: None,
            audio_reading: None,
            memory_reading: None,
            gpu_ms: None,
            memory: memory::MemoryProbe::default(),
            origin: Instant::now(),
            zoom: 1.0,
            timeline: [0.0, 1.0],
            backend: String::new(),
            active_sync: None,
            settings_scroll: 0.0,
            popup_scroll: 0.0,
            section_jump: None,
            outputs: Outputs::default(),
            output: None,
            device_track: None,
            #[cfg(all(test, target_os = "linux"))]
            buffer_retry: None,
            plan: None,
            scan_sync: options.snapshot.is_some(),
            graphics: Selection::new(settings.renderer, options.software),
        };
        let input = if let Some(demo) = options.demo {
            Some(Input::demo(demo))
        } else if !options.files.is_empty() {
            Some(Input::selected(&options.files)?)
        } else {
            None
        };
        if options.convert {
            model.page = Page::Convert;
            if let Some(input) = input {
                let featured = (input.sample == Some(Sample::Adx)).then(|| "remaster".to_owned());
                model.studio.select(input, options.chart.clone().or(featured))?;
                if options.snapshot.is_some() {
                    model.studio.finish()?;
                    if model.studio.loaded.is_some() {
                        model.studio.run()?;
                        model.studio.finish()?;
                    }
                }
            }
        } else if let Some(input) = input {
            model.open(input, options.chart.as_deref(), options.at)?;
        }
        if let Some(field) = options.view {
            model
                .song
                .as_mut()
                .context("a view requires a chart")?
                .switch(field.kind())?;
        }
        if options.settings {
            model.page = Page::Settings;
        } else if options.backups {
            model.page = Page::Backups;
        } else if options.calibrate {
            model.page = Page::Calibration;
        } else if options.diagnostics {
            model.page = Page::Diagnostics;
            if options.snapshot.is_some() {
                model.logs.inspect(&model.profile)?;
            }
        }
        if model.scan_sync && model.page == Page::Library {
            model.artwork.sample = Some(sample_cover()?);
        }
        if options.safe_mode && !model.scan_sync {
            model.tell(model.t("安全模式 · 试调不会保存", "Safe mode · Changes are temporary"));
        }
        if model.library.issue {
            model.tell(model.t(
                "无法读取曲库，已保留原文件，本次只在内存中记录",
                "Cannot load the library. Keeping the original and using memory for this session.",
            ));
        }
        if let Some(issue) = model.profile.issue() {
            model.tell(issue.message(model.settings.language));
        }
        Ok(model)
    }

    pub fn clock(&self) -> f64 {
        self.origin.elapsed().as_secs_f64()
    }

    /// Shows the controls again, for [`CONTROLS_LINGER`] seconds of playback (D831).
    pub fn reveal_controls(&mut self) {
        self.controls_shown = self.clock();
    }

    /// Whether the player hides its controls in this frame: playing with the setting on, for a while with no input,
    /// and with no panel, list, layout editor or typed speed open over it. Anything else keeps them shown and starts
    /// the wait again (D831).
    pub fn quiet_controls(&mut self) -> bool {
        let playing = self.is_playing();
        let open = self.popup.is_some()
            || self.menu.is_some()
            || self.shortcuts
            || self.editing_layout
            || self.speed_edit.is_some()
            || self.typed_rate.is_some();
        if !self.settings.hide || self.page != Page::Player || !playing || open {
            self.reveal_controls();
            return false;
        }
        self.clock() - self.controls_shown >= CONTROLS_LINGER
    }

    pub fn audible(&self) -> f64 {
        let now = self.clock();
        self.output.as_ref().map_or(now, |o| o.audible_time(now))
    }

    pub fn t(&self, zh: &'static str, en: &'static str) -> &'static str {
        match self.settings.language {
            Language::Chinese => zh,
            Language::English => en,
        }
    }

    pub fn count<N>(&self, n: N, zh: &'static str, one: &'static str, many: &'static str) -> String
    where
        N: std::fmt::Display + From<u8> + PartialEq,
    {
        let label = self.t(zh, if n == N::from(1) { one } else { many });
        format!("{n} {label}")
    }

    pub fn explain<'a>(&self, diagnostic: &'a urg_core::Diagnostic) -> &'a str {
        if self.settings.language == Language::Chinese
            && let Some(&message) = self.explanations.get(diagnostic.code.as_str())
        {
            return message;
        }
        &diagnostic.message
    }

    pub fn media_problem(&self, error: &anyhow::Error) -> Option<String> {
        use urg_client::exchange::Error;
        let (path, hint) = match error.downcast_ref()? {
            Error::Ambiguous(name) => (
                name,
                self.t(
                    "这个文件名对应多个路径。请移除同名文件，或先在谱包内按路径补齐。",
                    "This name matches more than one path. Remove the extra file or add it inside the package.",
                ),
            ),
            Error::Duplicate(name) => (
                name,
                self.t("请只选择一份同名文件。", "Choose just one file with this name."),
            ),
            Error::UnreadableResource(path) => (
                path,
                self.t(
                    "包内资源读取失败。请重新选择完整谱包，或同时选中谱包和同名替换文件。",
                    "Could not read this file. Choose an intact package or select it with a replacement file.",
                ),
            ),
            _ => return None,
        };
        Some(format!("{path} · {hint}"))
    }

    pub fn sync_label(&self) -> String {
        let label = |mode| self.vsync_name(mode);
        let wanted = self.settings.vsync.0;
        match self.active_sync {
            Some(actual) if actual != wanted => format!("{} → {}", label(wanted), label(actual)),
            _ => label(wanted).to_owned(),
        }
    }

    pub fn vsync_name(&self, mode: VSync) -> &'static str {
        match mode {
            VSync::On => self.t("开启", "On"),
            VSync::Off => self.t("关闭", "Off"),
            VSync::Adaptive => self.t("自适应", "Adaptive"),
            VSync::Fast => self.t("快速", "Fast"),
        }
    }

    pub fn has_media_notice(&self) -> bool {
        self.notice
            .as_ref()
            .is_some_and(|(_, expiry)| expiry.scope == NoticeScope::Media)
    }

    pub fn tell(&mut self, message: impl Into<String>) {
        self.show_notice(message.into(), NoticeScope::General);
    }

    pub(super) fn tell_output(&mut self, message: impl Into<String>) {
        self.show_notice(message.into(), NoticeScope::Output);
    }

    pub(super) fn tell_width_error(&mut self, message: String) {
        self.show_notice(message, NoticeScope::LaneWidth);
    }

    fn show_notice(&mut self, message: String, scope: NoticeScope) {
        let expiry = NoticeExpiry {
            at: self.clock() + 4.5,
            scope,
        };
        self.notice = Some((message, expiry));
    }

    pub(super) fn clear_output_notice(&mut self) {
        self.clear_notice(NoticeScope::Output);
    }

    pub(super) fn clear_width_error(&mut self) {
        self.clear_notice(NoticeScope::LaneWidth);
    }

    fn clear_notice(&mut self, scope: NoticeScope) {
        if self.notice.as_ref().is_some_and(|(_, expiry)| expiry.scope == scope) {
            self.notice = None;
        }
    }

    pub fn is_playing(&self) -> bool {
        self.song.as_ref().is_some_and(|s| s.player.is_playing(self.audible()))
    }

    pub fn resume_position(&self) -> Option<f64> {
        let player = &self.song.as_ref()?.player;
        let now = self.audible();
        if player.is_playing(now)
            || player.transport().loop_range().is_some()
            || player.transport().position(now).position != player.start()
        {
            return None;
        }
        self.library.active()?.resume_position(player.start(), player.end())
    }

    // A visit, a paused seek or a view change alone must not erase an unfinished listen.
    fn checkpoint(&mut self, now: f64) {
        if !std::mem::take(&mut self.progress_pending) {
            return;
        }
        let Some(song) = &self.song else { return };
        let player = &song.player;
        let head = player.transport().position(now);
        let at = head.position;
        let unfinished = !head.has_ended && player.start() < at && at < player.end();
        if self.library.checkpoint(unfinished.then_some(at)).is_err() {
            self.logs.record(Event::StorageFailed);
            self.tell(self.t(
                "播放进度未保存，请检查曲库权限或关闭其他写入窗口",
                "Progress not saved. Check permissions or close other writers.",
            ));
        }
    }

    pub fn animating(&self) -> bool {
        self.is_playing() || self.calibration.active()
    }

    fn clear_sync(&mut self) {
        self.sync_history.clear();
        self.sync_report = None;
        self.sync_audio = None;
    }

    pub fn clear_monitor(&mut self) {
        if self.settings.monitor {
            self.sync_history.finish();
        } else {
            self.clear_sync();
        }
        self.frame_meter.clear();
        self.monitor = None;
        self.stage_draw = None;
        self.audio_reading = None;
        self.memory_reading = None;
        self.gpu_ms = None;
        self.memory = memory::MemoryProbe::default();
        self.sample_draw = false;
    }

    pub fn sample_memory(&mut self, graphics: crate::gpu::GraphicsMemory) {
        self.memory_reading = Some(FrameMemory {
            resident: self.memory.take(),
            graphics,
        });
    }

    pub fn submitted(&mut self, start: Instant, finished: Instant, cpu: Option<Duration>) {
        self.sample_draw = false;
        if let Some(report) = self
            .frame_meter
            .submit_with_cpu(finished - self.origin, finished - start, cpu)
        {
            self.monitor = Some(report);
            // Sample exactly one subsequent frame per refresh. A dropped frame leaves this request pending.
            self.sample_draw = true;
            self.memory.refresh();
        }
    }

    pub fn pause(&mut self) {
        self.pause_sources();
        self.close_output();
    }

    fn pause_for_devices(&mut self) {
        let at = self.pause_sources();
        // Moving between the list and details may stop a sound test. It must
        // neither replace the song cursor nor bring the old stream back to life.
        if let Some(output) = self.take_output() {
            match output.into_track() {
                Ok(track) => self.device_track = track,
                Err(error) => self.output_failure(at, error.context(OutputInterrupted)),
            }
        }
    }

    fn pause_sources(&mut self) -> f64 {
        self.stop_output_test();
        self.clear_monitor();
        self.calibration.stop();
        let at = self.audible();
        if let Some(song) = &mut self.song {
            song.player.pause(at);
        }
        self.checkpoint(at);
        at
    }

    fn take_output(&mut self) -> Option<Output> {
        // Save the final callback data even if reopening the device later fails.
        self.audio_reading = None;
        let output = self.output.take()?;
        self.outputs.remember(&output);
        Some(output)
    }

    fn close_output(&mut self) {
        self.device_track = None;
        drop(self.take_output());
    }

    pub fn saved_message(&self) -> Option<String> {
        Some(match self.studio.done? {
            Done::Saved => self.t("已保存文件", "Saved file").to_owned(),
            Done::Extracted(n) => format!(
                "{} {}",
                self.t("已解包", "Extracted"),
                self.count(n, "个文件", "file", "files")
            ),
        })
    }

    fn check_selection(&self) -> Result<()> {
        anyhow::ensure!(
            self.backups.task() != Some(BackupTask::Restore),
            self.t("正在恢复", "Restore in progress")
        );
        Ok(())
    }

    pub fn preview_paths(&mut self, paths: &[PathBuf]) -> Result<()> {
        self.check_selection()?;
        self.library.preview(paths)
    }

    pub fn open_paths(&mut self, paths: &[PathBuf]) -> Result<()> {
        if self.page == Page::Convert {
            self.check_selection()?;
            self.library.cancel_open();
            self.studio.select_files(paths)
        } else {
            self.preview_paths(paths)
        }
    }

    #[cfg(test)]
    pub fn open_and_wait(&mut self, paths: &[PathBuf]) -> Result<()> {
        self.open_paths(paths)?;
        if self.page == Page::Convert {
            return self.studio.finish();
        }
        self.wait_for_open(Update::FileOpened)
    }

    #[cfg(test)]
    fn wait_for_open(&mut self, expected: Update) -> Result<()> {
        while self.library.busy() {
            let (task, result) = self.library.wait_for_job();
            if self.accept_library(task, result) == expected {
                return Ok(());
            }
        }
        anyhow::bail!("preview was not installed: {:?}", self.notice);
    }

    /// Run the same completion handlers as the window without polling unrelated UI work.
    #[cfg(test)]
    pub fn wait_for_library(&mut self) {
        while self.library.busy() {
            let (task, result) = self.library.wait_for_job();
            self.accept_library(task, result);
        }
    }

    #[cfg(test)]
    pub fn wait_for_difficulty(&mut self) -> Result<()> {
        self.wait_for_open(Update::DifficultyOpened)
    }

    fn open(&mut self, input: Input, id: Option<&str>, at: Option<f64>) -> Result<()> {
        let package = self.library.identify(&input)?;
        let id = id.or_else(|| self.library.preferred(&package));
        let id = id.or((input.sample == Some(Sample::Adx)).then_some("remaster"));
        let song = Song::open(input, id, self.scan_sync, self.settings.music_loading.options())?;
        self.install_song(song, package, at)
    }

    fn change_difficulty(&mut self, id: &str) -> Result<()> {
        let current = self.song.as_ref().context("no active song")?;
        let package = match self.library.active() {
            Some(entry) => entry.package.clone(),
            None => self.library.identify(&current.input)?,
        };
        let index = current
            .player
            .source()
            .document()
            .charts
            .iter()
            .position(|chart| chart.id == id)
            .context("unknown difficulty")?;
        self.library.difficulty(
            index,
            current.difficulty(id),
            package,
            self.settings.music_loading.options(),
        )
    }

    fn install_song(&mut self, mut song: Song, package: Package, at: Option<f64>) -> Result<()> {
        if let Some(previous) = &self.song {
            song.reuse_media(previous)?;
        }
        let player = &mut song.player;
        player.set_rate(0.0, self.settings.playback_rate())?;
        player.set_auto(self.settings.auto);
        if let Some(at) = at {
            player.seek(0.0, at)?;
        }
        self.checkpoint(self.audible());
        self.layout.retire();
        self.timeline = [player.start(), player.end()];
        self.clear_monitor();
        self.zoom = 1.0;
        self.plan = None;
        self.close_output();
        if !self.scan_sync {
            song.start_scan(self.song.as_mut());
        }
        self.calibration = Calibration::default();
        self.logs.reset();
        self.logs.record(Event::Loaded);
        self.page = Page::Player;
        self.backups.confirming = false;
        self.notice = None;
        if let Some(message) = song.issues.message(self.settings.language) {
            self.logs.record(Event::MediaSkipped);
            self.show_notice(message, NoticeScope::Media);
        }
        if self.library.visit(&mut song, package).is_err() {
            self.logs.record(Event::StorageFailed);
            self.tell(self.t(
                "最近记录未保存，请检查曲库权限或关闭其他写入窗口",
                "Recent item not saved. Check permissions or close other writers.",
            ));
        }
        let view = self.view_settings();
        song.player.set_scroll_rate(view.scroll)?;
        song.player.set_ring_speeds([view.ring_speed, view.touch_speed])?;
        self.song = Some(song);
        self.refresh_skin();
        // A converted preview can arrive from a worker using different options. Check its actual mapping,
        // even if this difficulty inherits every default and the previous difficulty had overrides.
        self.remap_layout();
        Ok(())
    }

    /// The pictures of the package's `extra.json` videos at song time `visual`, by their place in the file, with
    /// what the stage needs to place them (D810). A video that does not play then, or cannot be decoded, has none;
    /// the first that fails says why, as the background video does (D833).
    pub fn extra_frames(
        &mut self,
        visual: f64,
        playing: bool,
    ) -> Vec<Option<(Arc<RgbaImage>, urg_client::videos::Clip)>> {
        let enabled = self.view_settings().video_enabled();
        let software = self.graphics.software_only;
        let Some(song) = self.song.as_mut() else {
            return Vec::new();
        };
        let rate = playing.then_some(song.player.transport().rate());
        let Some(videos) = song.player.view().videos() else {
            return Vec::new();
        };
        let mut frames = Vec::with_capacity(song.extras.len());
        let mut failed = None;
        for (index, extra) in song.extras.iter_mut().enumerate() {
            let Some(movie) = extra.movie.as_mut() else {
                frames.push(None);
                continue;
            };
            let elapsed = videos.elapsed(index, visual, extra.duration);
            let Some(elapsed) = elapsed.filter(|_| enabled) else {
                movie.reset();
                frames.push(None);
                continue;
            };
            // A video that fails is left out; the others still play.
            let frame = match movie.frame(elapsed, rate, software, None) {
                Ok(frame) => frame,
                Err(issue) => {
                    failed = failed.or(Some(issue));
                    None
                }
            };
            frames.push(frame.map(|image| {
                let size = [f64::from(image.width()), f64::from(image.height())];
                let clip = urg_client::videos::Clip {
                    duration: extra.duration,
                    size,
                };
                (image, clip)
            }));
        }
        if let Some(issue) = failed
            && song.issues.video.is_none()
        {
            self.logs.record(Event::MediaSkipped);
            song.issues.video = Some(issue);
            if let Some(message) = song.issues.message(self.settings.language) {
                self.show_notice(message, NoticeScope::Media);
            }
        }
        frames
    }

    // A full settings page may never draw a stage before the user opens another chart.
    fn release_disabled_videos(&mut self) {
        if !self.view_settings().video_enabled()
            && let Some(song) = &mut self.song
        {
            for movie in song
                .movie
                .iter_mut()
                .chain(song.extras.iter_mut().filter_map(|item| item.movie.as_mut()))
            {
                movie.reset();
            }
        }
    }

    pub fn movie_frame(&mut self, visual: f64, playing: bool) -> Option<Arc<RgbaImage>> {
        let enabled = self.view_settings().video_enabled();
        let song = self.song.as_mut()?;
        let movie = song.movie.as_mut()?;
        if !enabled {
            movie.reset();
            if song.issues.video.take().is_some()
                && let Some((text, expiry)) = &mut self.notice
                && expiry.scope == NoticeScope::Media
            {
                // Keep the deadline for any remaining media issues. Never reopen a dismissed warning.
                if let Some(message) = song.issues.message(self.settings.language) {
                    *text = message;
                } else {
                    self.notice = None;
                }
            }
            return None;
        }
        let transport = song.player.transport();
        let rate = playing.then_some(transport.rate());
        match movie.frame(visual, rate, self.graphics.software_only, transport.loop_range()) {
            Ok(frame) => frame,
            Err(issue) => {
                self.logs.record(Event::MediaSkipped);
                song.issues.video = Some(issue);
                let message = song.issues.message(self.settings.language)?;
                if self.scan_sync {
                    eprintln!("{message}");
                }
                self.show_notice(message, NoticeScope::Media);
                None
            }
        }
    }

    fn poll_library(&mut self) -> Update {
        let Some((task, result)) = self.library.poll() else {
            return Update::Idle;
        };
        self.accept_library(task, result)
    }

    fn accept_library(&mut self, task: LibraryTask, result: Result<LibraryEvent>) -> Update {
        let result = match result {
            Ok(LibraryEvent::Cancelled) => return Update::Changed,
            Ok(LibraryEvent::Originals(originals)) => {
                if let Err(error) = self.library.collected(*originals) {
                    self.library_problem(task, &error);
                    return Update::Changed;
                }
                self.logs.record(Event::LibraryUpdated);
                if self.refresh_bookmarks().is_ok() {
                    self.tell(self.t("已收藏，保留原始文件", "Added to favorites with the original files."));
                } else {
                    self.logs.record(Event::StorageFailed);
                    self.tell(self.t(
                        "已收藏，重新打开谱面可刷新书签",
                        "Saved. Reopen the chart to reload bookmarks.",
                    ));
                }
                return Update::Changed;
            }
            Ok(LibraryEvent::Identified(source, package)) => self
                .library
                .prepare(task, *source, package, self.settings.music_loading.options())
                .map(|()| Update::Changed),
            Ok(LibraryEvent::Prepared {
                mut song,
                package,
                loading,
                at,
            }) => {
                // The settings page stays usable during preparation. Apply any change before starting the scan.
                let current = self.settings.music_loading.options();
                if current != loading
                    && let Some(music) = &mut song.audio
                {
                    *music = Arc::new(music.with_loading(current));
                }
                self.install_song(*song, package, at).map(|()| match task {
                    LibraryTask::Files => Update::FileOpened,
                    LibraryTask::Difficulty(_) | LibraryTask::Sample => Update::DifficultyOpened,
                    LibraryTask::Output => Update::OutputOpened,
                    _ => Update::Changed,
                })
            }
            Err(error) => Err(error),
        };
        result.unwrap_or_else(|error| {
            self.library_problem(task, &error);
            Update::Changed
        })
    }

    pub fn library_problem(&mut self, task: LibraryTask, error: &anyhow::Error) {
        if task == LibraryTask::Save {
            self.logs.record(Event::StorageFailed);
            self.tell(self.t(
                "未收藏，请检查存储空间、权限或原件完整性",
                "Could not save. Check space, permissions and file integrity.",
            ));
            return;
        }
        self.logs.record(Event::LoadFailed);
        if self.backups.task() == Some(BackupTask::Restore) {
            self.tell(self.t("正在恢复", "Restore in progress"));
            return;
        }
        if let Some(crate::song::SelectionLimit(mib)) = error.downcast_ref() {
            self.tell(format!(
                "{} {mib} MiB",
                self.t("所选文件合计不能超过", "Choose files totaling at most")
            ));
            return;
        }
        if let Some(message) = self.media_problem(error) {
            self.tell(message);
            return;
        }
        self.tell(match task {
            LibraryTask::Sample => self.t(
                "无法打开内置样谱，请选择其他谱面或检查安装",
                "Could not open the sample. Choose another chart or check the installation.",
            ),
            LibraryTask::Difficulty(_) => self.t(
                "未能切换难度，可继续预览当前谱面或选择其他难度",
                "Could not switch difficulty. Continue previewing this chart or choose another level.",
            ),
            LibraryTask::Output => self.t(
                "无法预览成品，请检查转换报告",
                "Could not preview the output. Check the report.",
            ),
            LibraryTask::Reselect => self.t(
                "请选择原谱面和相同的媒体文件",
                "Select the original chart and the same media files.",
            ),
            LibraryTask::Reopen => self.t(
                "原件缺失或损坏，请重新选择原始文件",
                "Original missing or damaged. Choose the original files again.",
            ),
            _ => self.t("无法打开，请选择一份谱面及其媒体", "Choose one chart and its media"),
        });
    }

    fn poll_studio(&mut self) -> bool {
        // Preserve the result and retry controls of a write started after requesting an output preview.
        if self.studio.writing() && self.library.opening_task() == Some(LibraryTask::Output) {
            self.library.cancel_open();
        }
        let Some(result) = self.studio.poll() else {
            return false;
        };
        match result {
            Err(error) if self.studio.queued_input.is_none() => self.library_problem(LibraryTask::Files, &error),
            Err(_) => self.logs.record(Event::LoadFailed),
            Ok(_) if self.studio.error.is_some() => {
                self.logs.record(Event::ConversionFailed);
            }
            Ok(Conversion::Converting) => {
                self.logs.record(Event::Converted);
                if self.studio.product.as_ref().is_some_and(|p| p.readback.is_ok()) {
                    self.logs.record(Event::Readback);
                }
            }
            Ok(_) => {}
        }
        true
    }

    pub fn wake_on_completion(&mut self, wake: crate::worker::Wake) {
        self.library.wake = wake.clone();
        self.skins.wake = wake.clone();
        self.layout.wake = wake;
    }

    pub fn poll(&mut self) -> Update {
        let mut changed = self.poll_studio();
        changed |= self.outputs.poll();
        changed |= self.poll_output_test();
        changed |= self.poll_logs();
        changed |= self.poll_backup();
        if self.calibration.active() || self.calibration.checking() {
            let before = self.settings;
            changed |= self.poll_calibration();
            if before != self.settings {
                self.settings_changed(before);
            }
        }
        let update = self.poll_library();
        changed |= self.poll_layout();
        changed |= self.poll_skins();
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, expiry)| self.clock() >= expiry.at)
        {
            self.notice = None;
            changed = true;
        }
        let playing = self.is_playing();
        if !playing && self.progress_pending {
            self.checkpoint(self.audible());
            changed = true;
        }
        let before = self.song.as_ref().map(|song| song.issues.background_failures());
        match self.artwork.poll(self.song.as_mut(), self.page == Page::Library) {
            Ok(ready) => changed |= ready,
            Err(_) => {
                self.logs.record(Event::MediaSkipped);
                self.tell(self.t("曲绘载入失败，可继续预览", "Artwork unavailable. Preview continues."));
                changed = true;
            }
        }
        if let Some(song) = &mut self.song {
            changed |= song.poll(playing);
            if before != Some(song.issues.background_failures()) {
                if let Some(message) = song.issues.message(self.settings.language) {
                    self.logs.record(Event::MediaSkipped);
                    self.show_notice(message, NoticeScope::Media);
                } else {
                    self.clear_notice(NoticeScope::Media);
                }
                changed = true;
            }
        }
        if let Some(output) = &self.output {
            if let Err(error) = output.check() {
                self.output_failure(self.audible(), error);
                changed = true;
            } else if playing && output.needs_default_buffer() {
                self.recover_buffer(self.audible());
                changed = true;
            }
        }
        if changed && update == Update::Idle {
            Update::Changed
        } else {
            update
        }
    }

    fn recover_buffer(&mut self, at: f64) {
        #[cfg(all(test, target_os = "linux"))]
        {
            self.buffer_retry = self.song.as_ref().map(|s| (at, s.player.transport().position(at)));
        }
        match self.retry_default_buffer(at) {
            Ok(()) => self.tell_output(self.t(
                "低延迟播放多次欠载，暂用自动缓冲",
                "Repeated underruns. Using Auto buffer for this playback.",
            )),
            // A missing or unidentified route must never resume automatically on another device.
            Err(error) => self.output_failure(at, error.context(OutputInterrupted)),
        }
    }

    fn retry_default_buffer(&mut self, audible: f64) -> Result<()> {
        let output = self.take_output().context(OutputInterrupted)?;
        self.song.as_ref().context("no active song")?;
        let next = output.retry_current_track()?;
        self.outputs.continued_on_auto(next.endpoint().key);
        self.output = Some(next);
        self.sync(audible, false, false)
    }

    fn output_failure(&mut self, audible: f64, error: anyhow::Error) {
        self.logs.record(Event::OutputLost);
        self.close_output();
        self.plan = None;
        if error.is::<OutputInterrupted>() {
            if let Some(song) = &mut self.song {
                song.player.pause(audible);
            }
            self.tell_output(self.t(
                "音频输出中断，已暂停。检查设备后按播放继续",
                "Audio interrupted. Check the output, then press Play to resume.",
            ));
        } else {
            // A decoder or startup error still allows a silent preview. Change clock domains
            // at the last audible sample so losing the device latency does not skip ahead.
            let wall = self.clock();
            if let Some(song) = &mut self.song {
                rebase(&mut song.player, audible, wall, None);
            }
            self.tell_output(self.t(
                "音频不可用，继续无声预览。检查音乐和设备，暂停后重试",
                "Silent preview. Check the music and output, then pause and play to retry.",
            ));
        }
    }

    pub(super) fn live_output(&self) -> Option<&urg_client::audio::Endpoint> {
        self.output.as_ref().map(Output::endpoint)
    }

    pub fn live_latency(&self) -> String {
        latency_text(self.output.as_ref().and_then(Output::callback_latency))
    }

    pub fn sound_status(&self) -> String {
        self.output.as_ref().map_or_else(
            || {
                let Some(last) = self.outputs.latest() else {
                    return "—".to_owned();
                };
                let label = if last.is_test {
                    self.t("上次试音", "Last test")
                } else {
                    self.t("上次播放", "Last playback")
                };
                format!("{label}  ·  {}", latency_text(last.latency))
            },
            |o| {
                let delay = latency_text(o.callback_latency());
                let period = o.callback_frames().map_or_else(String::new, |n| {
                    format!("  ·  {}", self.count(n, "帧", "frame", "frames"))
                });
                let mut status = format!(
                    "{} Hz{period}  ·  {delay}  ·  {}",
                    o.rate(),
                    self.count(o.underruns(), "次欠载", "underrun", "underruns")
                );
                if o.priority_limited() {
                    status.push_str(self.t("  ·  普通优先级", "  ·  Normal priority"));
                }
                if o.recovered_startup() {
                    status.push_str(self.t("  ·  启动已恢复", "  ·  Startup recovered"));
                }
                status
            },
        )
    }

    fn prepare_output(&mut self) -> Result<()> {
        // Toggle pauses the mixer but leaves the old stream open. A backend
        // can keep delivering silence even after its endpoint disappears.
        // A fresh selection is only for explicit play, never automatic recovery.
        let route = OutputRoute::resolve(self.settings.preferred_output)?;
        let key = route.endpoint().key;
        let profile = self.profile.tuning(key).profile();
        if let Some(output) = &self.output
            && key.is_some()
            && output.endpoint().key == key
            && output.channel_mix() == profile.channels
            && !output.format().differs_from(profile)
        {
            return Ok(());
        }
        // Transfer only the source cursor, including warmed practice loops.
        // The new stream gets its own queue, clock and actual device settings.
        let track = if let Some(previous) = self.take_output() {
            previous.into_track()?
        } else if let Some(track) = self.device_track.take() {
            Some(track)
        } else {
            self.song.as_ref().context("no active song")?.track()?
        };
        self.output = Some(route.open(self.origin, track, profile)?);
        Ok(())
    }

    pub(super) fn forget_hit_sounds(&mut self) {
        self.plan = None;
        self.layout.forget_audio();
    }

    pub(super) fn refresh_hit_sounds(&mut self) {
        self.forget_hit_sounds();
        let at = self.audible();
        if let Err(error) = self.sync(at, false, true) {
            self.output_failure(at, error);
        }
    }

    pub fn chart_music(&self) -> i8 {
        self.library.overrides().music_offset.unwrap_or_default()
    }

    pub fn normalizes_music(&self) -> bool {
        self.library
            .overrides()
            .normalize_music
            .unwrap_or(self.settings.normalize_music)
    }

    pub fn music_volume(&self, offset: i8) -> f32 {
        let base = adjusted_music(self.settings.controls.music, offset);
        if self.normalizes_music()
            && let Some(crate::song::MusicLevel::Ready(level)) = self.song.as_ref().map(|song| song.music_level())
        {
            return (f64::from(base) * level.gain()).min(1.0) as f32;
        }
        base
    }

    fn playback_controls(&self) -> Controls {
        let mut controls = self.settings.playback_controls();
        controls.music = self.music_volume(self.chart_music());
        controls
    }

    fn sync(&mut self, at: f64, start: bool, mix_only: bool) -> Result<()> {
        let preferred = self.settings.preferred_output;
        if start && self.song.is_some() {
            self.prepare_output()?;
        }
        let controls = self.playback_controls();
        let hit_levels = self.view_settings().hit_levels;
        let Some(song) = &mut self.song else { return Ok(()) };
        let Some(output) = &mut self.output else { return Ok(()) };
        let now = self.origin.elapsed().as_secs_f64();
        if !mix_only {
            self.sync_history.finish();
            self.audio_reading = None;
            rebase(&mut song.player, at, now, NonZeroU32::new(output.rate()));
        }
        let plan = self.plan.get_or_insert_with(|| match self.skins.ready() {
            Some(skin) => Plan::with_hit_sounds(&song.player, controls, &skin.sounds),
            None => Plan::new(&song.player, controls),
        });
        plan.update(&song.player, controls);
        plan.set_hit_levels(hit_levels);
        let actual = self.profile.tuning(output.endpoint().key);
        plan.set_output_profile(actual.profile())?;
        if mix_only {
            output.update_mix(plan.clone())
        } else {
            output.apply(plan.clone(), now)
        }?;
        if start {
            let device_changed = preferred.is_some() && output.endpoint().key != preferred;
            let format = output.format();
            self.report_fallback(device_changed, format, actual);
        }
        Ok(())
    }

    fn convert(&mut self, command: Command, reverse: bool) -> Result<()> {
        // Reading other report sections or expanding the form leaves the requested chart and timing row intact.
        let changes_output = match command {
            Command::Change(choice) => choice != Choice::Advanced,
            Command::Run | Command::Browse(Section::Timing) | Command::Back(Section::Timing) => true,
            _ => false,
        };
        if matches!(command, Command::Current | Command::Demo(_))
            || (changes_output && self.library.opening_task() == Some(LibraryTask::Output))
        {
            self.library.cancel_open();
        }
        match command {
            Command::Current => {
                let song = self.song.as_ref().context("no chart in the player")?;
                self.studio
                    .select(song.input.clone(), Some(song.player.id().to_owned()))
            }
            Command::Demo(which) => {
                let id = (which == Sample::Adx).then(|| "remaster".to_owned());
                self.studio.select(Input::demo(which), id)
            }
            Command::Change(key) => {
                let picked = self.picked.take();
                self.studio.change(key, reverse, picked)
            }
            Command::EditWidth => {
                self.studio.focus_width();
                Ok(())
            }
            Command::Run => {
                if let Err(error) = self.studio.run() {
                    if error.is::<crate::convert::InvalidWidth>() {
                        return Err(error.context(self.t(
                            "轨道宽度请填入正数或留空",
                            "Enter a positive lane width or leave it blank.",
                        )));
                    }
                    return Err(error);
                }
                self.logs.record(Event::ConversionStarted);
                Ok(())
            }
            Command::Browse(section) => self.studio.browse(section, reverse),
            Command::Back(section) => self.studio.browse(section, !reverse),
            Command::Preview(kind) => self.library.preview_output(self.studio.preview(kind)?),
            // The window handles the path picker.
            Command::Save(_) | Command::Unpack(_) => Ok(()),
        }
    }

    pub fn reselect(&mut self, card: usize, level: usize, files: &[PathBuf]) -> Result<()> {
        self.check_selection()?;
        self.library.reselect(card, level, files)
    }

    fn browse(&mut self, command: Browse, reverse: bool) -> Result<()> {
        match command {
            Browse::Pick(card, level) => {
                self.library.cancel_open();
                let (entry, id) = self.library.pick(card, level)?;
                let sample = self.library.sample(&entry.card.id);
                if self.song.as_ref().is_some_and(|song| song.input.sample == sample)
                    && self
                        .library
                        .active()
                        .is_some_and(|active| active.card.id == entry.card.id)
                {
                    self.change_difficulty(&id)?;
                } else if let Some(sample) = sample {
                    self.library.open_sample(
                        sample,
                        entry.package.clone(),
                        id,
                        self.settings.music_loading.options(),
                    )?;
                } else {
                    self.library.reopen(card, level)?;
                }
            }
            Browse::Confirm if self.library.browser.confirming => {
                self.library.clear_recent()?;
                self.tell(self.t(
                    "已清除最近记录，保留收藏、书签和校正",
                    "History cleared. Favorites, bookmarks and offsets kept.",
                ));
            }
            _ => {
                let picked = self.picked.take();
                self.library
                    .browser
                    .control(command, reverse, picked, &self.library.entries);
            }
        }
        Ok(())
    }

    // Each index transaction reads the latest row, including changes from another window.
    fn refresh_bookmarks(&mut self) -> Result<()> {
        if let (Some(song), Some(entry)) = (&mut self.song, self.library.active()) {
            *song.player.bookmarks_mut() = entry.bookmarks()?;
        }
        Ok(())
    }

    fn favorite(&mut self) -> Result<()> {
        let Some(song) = &self.song else { return Ok(()) };
        if self.library.temporary() && !self.library.favorite() {
            self.tell(self.t(
                "本次未启用曲库存储，无法收藏",
                "Enable local library storage before saving favorites.",
            ));
            return Ok(());
        }
        self.library.toggle(&song.input)?;
        self.refresh_bookmarks()?;
        let message = if self.library.writing() {
            self.t("正在保存原始文件…", "Saving original files…")
        } else if self.library.favorite() {
            self.t("已收藏", "Added to favorites.")
        } else {
            self.t("已取消收藏，原件已保留", "Removed from favorites. Originals kept.")
        };
        self.tell(message);
        Ok(())
    }

    pub fn apply(&mut self, action: Action, reverse: bool, fraction: Option<f64>) -> Result<()> {
        if self.backups.task() == Some(BackupTask::Restore) {
            self.tell(self.t("恢复完成后可继续操作", "Wait for the restore to finish."));
            return Ok(());
        }
        if matches!(action, Action::Page(_) | Action::Tune(_) | Action::ResetTuning) {
            self.stop_output_test();
        }
        let before = self.settings;
        let result = self.perform(action, reverse, fraction);
        if result.is_err() {
            self.logs.record(Event::ActionFailed);
        }
        if before != self.settings {
            self.settings_changed(before);
            if self.profile.safe_mode()
                && let Action::Adjust(control) = action
            {
                self.session.trial(control, self.settings);
            }
        }
        result
    }

    /// Keep the part of the HUD that the layout editor let go at `area` of `panel`, docked to `side` if it was
    /// pulled there (D819).
    pub fn place_part(
        &mut self,
        part: urg_client::hud::Part,
        side: Option<urg_client::hud::Side>,
        area: urg_client::hud::Box,
        panel: urg_client::hud::Box,
    ) {
        let before = self.settings;
        match side {
            Some(side) => self.settings.hud_layout.dock(part, side, area, panel),
            None => self.settings.hud_layout.set(part, area, panel),
        }
        if before != self.settings {
            self.settings_changed(before);
        }
    }

    fn settings_changed(&mut self, before: Settings) {
        if !self.settings.monitor {
            self.clear_sync();
        } else if (adjusted_music(before.controls.music, self.chart_music()) > 0.0)
            != (self.playback_controls().music > 0.0)
        {
            self.sync_history.finish();
        }
        self.logs.record(Event::SettingsChanged);
        self.profile.update(before, self.settings, Instant::now());
    }

    fn perform(&mut self, action: Action, reverse: bool, fraction: Option<f64>) -> Result<()> {
        let picked = self.picked.take();
        match action {
            Action::Pick(index) => return self.pick(index),
            Action::MenuPage(step) => {
                self.move_menu(step);
                return Ok(());
            }
            Action::Skin(cmd) => {
                self.skin_action(cmd, picked);
                return Ok(());
            }
            Action::EditLayout => {
                self.editing_layout = !self.editing_layout && self.page == Page::Player;
                self.popup = None;
                return Ok(());
            }
            Action::ResetLayout => {
                self.settings.hud_layout.clear();
                return Ok(());
            }
            // The window moves the part while the pointer is held, and keeps it where it is let go.
            Action::MovePart(_) => return Ok(()),
            Action::CloseMenu => {
                self.menu = None;
                return Ok(());
            }
            Action::Shortcuts => {
                self.shortcuts = !self.shortcuts && self.page == Page::Player;
                self.popup = None;
                return Ok(());
            }
            Action::Sections => {
                self.section_jump = picked.and_then(|index| self.sections().get(index).map(|&(id, _)| id));
                return Ok(());
            }
            Action::JumpTo(section) => {
                if self.page == Page::Settings {
                    self.section_jump = Some(section);
                }
                return Ok(());
            }
            Action::Popup(popup) => {
                if popup == Popup::Skins && self.page == Page::Settings && self.song.is_some() {
                    let scroll = self.settings_scroll;
                    self.perform(Action::Page(Page::Player), false, None)?;
                    self.skins.settings_return = Some(scroll);
                } else if popup == Popup::Skins
                    && self.popup == Some(popup)
                    && let Some(scroll) = self.skins.settings_return.take()
                {
                    self.perform(Action::Page(Page::Settings), false, None)?;
                    self.settings_scroll = scroll;
                    return Ok(());
                } else {
                    self.skins.settings_return = None;
                }
                self.skins.pending = None;
                self.skins.editor = None;
                self.skins.tab = crate::skins::Tab::Mix;
                self.popup = (self.popup != Some(popup) && self.page == Page::Player).then_some(popup);
                if self.popup == Some(Popup::Skins) {
                    self.update_skin_rows();
                }
                self.popup_scroll = 0.0;
                self.section_jump = None;
                self.shortcuts = false;
                self.menu = None;
                return Ok(());
            }
            Action::Convert(command) => {
                self.picked = picked;
                let result = self.convert(command, reverse);
                self.picked = None;
                return result;
            }
            Action::Backup(Backup::Apply) => return self.start_backup(BackupTask::Restore, Vec::new()),
            Action::Backup(command) => return self.backups.change(command),
            Action::Calibrate(command) => return self.calibrate(command),
            Action::EnableMonitor if self.page == Page::Sync => {
                self.settings.monitor = true;
                return Ok(());
            }
            Action::ClearSync if self.page == Page::Sync => {
                self.settings_scroll = 0.0;
                self.clear_sync();
                return Ok(());
            }
            Action::TestOutput(key) => return self.test_output(key),
            Action::StopOutputTest => {
                self.stop_output_test();
                return Ok(());
            }
            Action::SelectOutput(key) => return self.select_output(key),
            Action::Tune(control) => return self.tune(Some(control), reverse, fraction),
            Action::ResetTuning => return self.tune(None, false, None),
            Action::RefreshOutputs if self.page == Page::Outputs => {
                self.outputs.refresh();
                return Ok(());
            }
            Action::Log(command) if self.page == Page::Diagnostics => {
                self.log_action(command, reverse);
                return Ok(());
            }
            Action::Browse(command) => {
                self.picked = picked;
                let result = self.browse(command, reverse);
                self.picked = None;
                return result;
            }
            Action::Favorite => return self.favorite(),
            Action::Page(mut page) => {
                self.skins.settings_return = None;
                self.skins.editor = None;
                self.skins.pending = None;
                self.editing_layout = false;
                self.shortcuts = false;
                self.popup = None;
                self.section_jump = None;
                if page == Page::Player && self.song.is_none() {
                    page = Page::Library;
                }
                self.backups.confirming = false;
                if matches!(self.page, Page::Calibration | Page::Sync)
                    && !matches!(page, Page::Calibration | Page::Sync)
                {
                    self.calibration = Calibration::default();
                }
                if page == Page::Diagnostics {
                    self.logs.enter()?;
                } else if self.page == Page::Diagnostics {
                    self.logs.reset();
                }
                match page {
                    Page::Outputs | Page::Device(_) => self.pause_for_devices(),
                    Page::Player => {}
                    Page::Library
                    | Page::Settings
                    | Page::Convert
                    | Page::Backups
                    | Page::Calibration
                    | Page::Sync
                    | Page::Diagnostics => self.pause(),
                }
                self.sync_report = if page == Page::Sync {
                    self.sync_history.report()
                } else {
                    None
                };
                if page == Page::Convert && self.studio.input.is_none() && self.song.is_some() {
                    self.convert(Command::Current, false)?;
                }
                if let Page::Device(key) = page {
                    self.check_device(key)?;
                    self.outputs.probe.select(self.outputs.find(key).map(|_| key));
                } else {
                    self.outputs.probe.select(None);
                }
                if page == Page::Outputs && !matches!(self.page, Page::Device(_)) {
                    self.outputs.refresh();
                }
                self.library.browser.blur();
                self.studio.width_editor = None;
                self.library.cancel_open();
                self.page = page;
                self.settings_scroll = 0.0;
                return Ok(());
            }
            Action::Scope(key) => return self.toggle_scope(key),
            Action::ResetChartOffset => return self.set_chart_offset(0),
            Action::ResetChartMusic => return self.perform(Action::Adjust(Setting::ChartMusic), false, Some(0.5)),
            Action::ResetOutputOffset => {
                self.settings.outputs.reset();
                return Ok(());
            }
            Action::Adjust(key) => {
                self.picked = picked;
                let result = self.adjust(key, reverse, fraction);
                self.picked = None;
                result?;
                if !matches!(
                    key,
                    Setting::Pitch
                        | Setting::Nightcore
                        | Setting::Auto
                        | Setting::Music
                        | Setting::ChartMusic
                        | Setting::NormalizeMusic
                        | Setting::Hits
                        | Setting::HitLevel(_)
                        | Setting::Guide
                ) {
                    return Ok(());
                }
            }
            Action::Switch(field) => {
                self.request_layout(field);
                return Ok(());
            }
            Action::Difficulty => {
                if let Some(song) = &self.song {
                    let charts = &song.player.source().document().charts;
                    let index = charts
                        .iter()
                        .position(|chart| chart.id == song.player.id())
                        .context("unknown chart")?;
                    if charts.len() > 1 {
                        let from = self.library.pending_difficulty().unwrap_or(index);
                        let next = picked.unwrap_or_else(|| cycle(from, charts.len(), reverse));
                        if next == index {
                            self.library.cancel_open();
                            return Ok(());
                        }
                        let id = charts[next].id.clone();
                        self.change_difficulty(&id)?;
                    }
                }
                return Ok(());
            }
            Action::Scroll => {
                // One step of the current view's own speed: the ring's tap speed or the falling multiplier (D813).
                let which = self.view_speed();
                let value = which.stepper().moved(self.speed(which), if reverse { -1 } else { 1 });
                return self.set_speed(which, value);
            }
            Action::SpeedPopup => {
                self.edit_speed(self.view_speed(), true);
                return Ok(());
            }
            Action::EditSpeed(which) => {
                self.edit_speed(which, false);
                return Ok(());
            }
            Action::SlideSpeed(which) => {
                let Some(share) = fraction else { return Ok(()) };
                return self.set_speed(which, which.stepper().at_share(share));
            }
            _ => {}
        }
        let resume = if action == Action::Resume {
            let Some(position) = self.resume_position() else {
                return Ok(());
            };
            Some(position)
        } else {
            None
        };
        let at = self.audible();
        let Some(song) = &mut self.song else { return Ok(()) };
        let player = &mut song.player;
        let position = player.transport().position(at).position;
        let playing = player.is_playing(at);
        let mut start = false;
        let mut center = false;
        match action {
            Action::Toggle if playing => player.pause(at),
            Action::Toggle | Action::Resume => {
                if let Some(position) = resume {
                    player.seek(at, position)?;
                }
                player.play(at);
                self.progress_pending = true;
                start = true;
            }
            Action::Start => player.seek(at, player.start())?,
            Action::End => {
                player.pause(at);
                player.seek(at, player.end())?;
            }
            Action::Seek => {
                let [a, b] = self.timeline;
                let Some(value) = fraction else { return Ok(()) };
                player.seek(at, a + (b - a) * value.clamp(0.0, 1.0))?;
            }
            Action::Step(n) | Action::Frame(n) => {
                let unit = if matches!(action, Action::Frame(_)) {
                    UNITS[3]
                } else {
                    UNITS[self.settings.unit]
                };
                player.seek(at, player.timeline().step(position, unit, n))?;
            }
            Action::Loop => {
                if player.transport().loop_range().is_some() {
                    player.seek(at, position)?;
                    player.set_loop(at, None)?;
                    self.tell(self.t("已关闭循环", "Loop cleared"));
                } else if let Some(first) = song.pending_loop.take() {
                    if (first - position).abs() < SAME_BOOKMARK {
                        self.tell(self.t("已取消设置 A", "A cleared"));
                        return Ok(());
                    }
                    player.begin_loop(at, first, position)?;
                    self.tell(self.t("已开启循环", "Loop enabled"));
                } else {
                    song.pending_loop = Some(position);
                    self.tell(self.t("已设 A 点，再按 L 设置 B 点", "A set. Press L again to set B."));
                    return Ok(());
                }
            }
            Action::Mark => {
                match self.library.mark(position, player.bookmarks()) {
                    Ok(marks) => *player.bookmarks_mut() = marks,
                    Err(_) => self.tell(self.t(
                        "未能保存书签，请检查曲库权限后重试",
                        "Bookmark not saved. Check library permissions and try again.",
                    )),
                }
                return Ok(());
            }
            Action::NextMark => {
                let marks = player.bookmarks();
                if let Some(mark) = marks.next_after(position).or_else(|| marks.list().first()) {
                    player.seek(at, mark.position)?;
                } else {
                    self.tell(self.t("按 B 添加书签", "Press B to set a bookmark."));
                    return Ok(());
                }
            }
            Action::Zoom => {
                self.zoom = choose(&ZOOM_LEVELS, self.zoom, reverse, picked);
                center = true;
            }
            Action::Unit => {
                self.settings.unit = picked
                    .filter(|&index| index < UNITS.len())
                    .unwrap_or_else(|| cycle(self.settings.unit, UNITS.len(), reverse));
                return Ok(());
            }
            Action::Speed => {
                // A typed rate can fall between the listed ones, and R moves on to the next listed rate (D814).
                let rate = self
                    .typed_rate
                    .take()
                    .or_else(|| picked.and_then(|index| CHOICES.rates.get(index).copied()))
                    .unwrap_or_else(|| CHOICES.moved_rate(self.settings.rate, if reverse { -1 } else { 1 }, true));
                player.seek(at, position)?;
                player.set_rate(at, CHOICES.playback_rate(rate, self.settings.nightcore))?;
                self.settings.rate = rate;
            }
            Action::Adjust(Setting::Nightcore) => {
                player.seek(at, position)?;
                player.set_rate(at, self.settings.playback_rate())?;
            }
            Action::Adjust(_) => player.set_auto(self.settings.auto),
            _ => return Ok(()),
        }
        if center {
            self.center(position);
            return Ok(());
        }
        if matches!(action, Action::Toggle | Action::Resume | Action::End) {
            self.clear_monitor();
            if !start {
                self.checkpoint(at);
            }
        }
        let event = match action {
            Action::Toggle if playing => Some(Event::Pause),
            Action::Toggle | Action::Resume => Some(Event::Play),
            Action::Loop => Some(Event::Loop),
            Action::Speed | Action::Adjust(Setting::Nightcore) => Some(Event::Speed),
            Action::Seek | Action::Step(_) | Action::Frame(_) | Action::Start | Action::End | Action::NextMark => {
                Some(Event::Seek)
            }
            _ => None,
        };
        if let Some(event) = event {
            self.logs.record(event);
        }
        // Overlap cold video startup with output setup. The next draw still
        // samples the actual audio clock and any newly selected device offset.
        if start
            && !self.scan_sync
            && self.page == Page::Player
            && self.view_settings().video_enabled()
            && let Some(song) = &self.song
            && song.movie.is_some()
        {
            let offset = f64::from(self.visual_offset_ms()) / 1000.0;
            let visual = song.player.sample(at, None, offset).visual;
            let _ = self.movie_frame(visual, true);
        }
        let mix_only = matches!(action, Action::Adjust(key) if key != Setting::Nightcore);
        if let Err(error) = self.sync(at, start, mix_only) {
            self.output_failure(at, error);
        }
        Ok(())
    }

    pub fn scroll_by(&mut self, delta: f32, limit: f32) -> bool {
        let scroll = match self.page {
            Page::Convert => {
                self.studio.reveal_output = false;
                &mut self.studio.scroll
            }
            Page::Settings | Page::Sync | Page::Device(_) => &mut self.settings_scroll,
            Page::Player if self.popup.is_some() => &mut self.popup_scroll,
            Page::Outputs => &mut self.outputs.scroll,
            Page::Library => &mut self.library.browser.scroll,
            Page::Backups => &mut self.backups.scroll,
            Page::Diagnostics => &mut self.logs.scroll,
            _ => return false,
        };
        *scroll = (*scroll + delta).clamp(0.0, limit);
        true
    }

    pub fn center(&mut self, position: f64) {
        if let Some(song) = &self.song {
            let start = song.player.start();
            let end = song.player.end();
            let length = (end - start) / self.zoom;
            let left = (position - length * 0.5).min(end - length).max(start);
            self.timeline = [left, left + length];
        }
    }

    pub fn visual_offset_ms(&self) -> i32 {
        self.visual_for_chart(self.library.chart_offset())
    }

    pub fn visual_for_chart(&self, chart_ms: i32) -> i32 {
        let actual = self.live_output().and_then(|device| device.key);
        self.settings.output_offset_ms() + chart_ms - self.profile.tuning(actual).audio_ms
    }

    fn set_chart_offset(&mut self, ms: i32) -> Result<()> {
        let message = self.t(
            "无法保存本谱画面偏移，请检查曲库权限后重试",
            "Cannot save this chart offset. Check library permissions and retry.",
        );
        self.library.set_chart_offset(ms).context(message)?;
        self.refresh_bookmarks().context(message)
    }

    fn adjust(&mut self, key: Setting, reverse: bool, fraction: Option<f64>) -> Result<()> {
        let picked = self.picked.take();
        let s = &mut self.settings;
        // Keep all typed preview choices on the same write path. Layout choices also rebuild the view.
        macro_rules! view_toggle {
            ($field:ident) => {{
                if let Some(local) = self.library.overrides().$field {
                    self.edit_view(|prefs| prefs.$field = Some(!local))?;
                } else {
                    s.$field = !s.$field;
                }
                self.remap_layout();
                return Ok(());
            }};
        }
        macro_rules! view_choice {
            ($field:ident, $list:ident $(, $refresh:ident)?) => {{
                let local = self.library.overrides().$field;
                let value = pick_preview(&CHOICES.$list, local.unwrap_or(s.$field), reverse, picked);
                if local.is_some() {
                    self.edit_view(|prefs| prefs.$field = Some(value))?;
                } else {
                    s.$field = value;
                }
                $(self.$refresh();)?
                return Ok(());
            }};
        }
        let volume = |value: f32| {
            fraction.map_or_else(
                || {
                    let change = if reverse { -0.05 } else { 0.05 };
                    (value + change).clamp(0.0, 1.0)
                },
                |v| v.clamp(0.0, 1.0) as f32,
            )
        };
        match key {
            Setting::Language => s.language = choose(&LANGUAGES, s.language, reverse, picked),
            Setting::Theme => s.light = choose(&[false, true], s.light, reverse, picked),
            Setting::NoteSpeed
            | Setting::RingSpeed
            | Setting::TouchSpeed
            | Setting::AppearRate
            | Setting::SlideFadeMs => {
                // A slider gives a share of the range; a press or a key moves one step (D813).
                let which = match key {
                    Setting::NoteSpeed => Speed::Lines,
                    Setting::RingSpeed => Speed::Ring,
                    Setting::AppearRate => Speed::Growth,
                    Setting::SlideFadeMs => Speed::SlideFade,
                    _ => Speed::Touch,
                };
                let stepper = which.stepper();
                let value = match fraction {
                    Some(share) => stepper.at_share(share),
                    None => stepper.moved(self.speed(which), if reverse { -1 } else { 1 }),
                };
                return self.set_speed(which, value);
            }
            Setting::Auto => s.auto = !s.auto,
            Setting::Nightcore => s.nightcore = !s.nightcore,
            Setting::Pitch => {
                s.controls.pitch = if s.controls.pitch == Pitch::Keep {
                    Pitch::FollowSpeed
                } else {
                    Pitch::Keep
                }
            }
            Setting::Music => s.controls.music = volume(s.controls.music),
            Setting::NormalizeMusic => {
                if let Some(value) = self.library.overrides().normalize_music {
                    self.edit_view(|prefs| prefs.normalize_music = Some(!value))?;
                } else {
                    s.normalize_music = !s.normalize_music;
                }
            }
            Setting::ChartMusic => {
                let old = self.chart_music();
                let next = fraction.map_or_else(
                    || (old + if reverse { -5 } else { 5 }).clamp(-100, 100),
                    music_offset_at,
                );
                let was_muted = self.playback_controls().music == 0.0;
                self.edit_view(|prefs| prefs.music_offset = (next != 0).then_some(next))?;
                if was_muted != (self.playback_controls().music == 0.0) {
                    self.sync_history.finish();
                }
            }
            Setting::Hits => s.controls.hits = volume(s.controls.hits),
            Setting::HitLevel(group) => {
                let mut local = self.library.overrides().hit_levels;
                let old = local.get(group).or_else(|| s.hit_levels.get(group)).unwrap_or(100);
                let max = urg_library::local::HitLevels::MAX;
                let value = fraction.map_or_else(
                    || old.saturating_add_signed(if reverse { -5 } else { 5 }).min(max),
                    |f| (f.clamp(0.0, 1.0) * f64::from(max)).round() as u8,
                );
                if local.get(group).is_some() {
                    local.set(group, Some(value)).map_err(anyhow::Error::msg)?;
                    self.edit_view(|prefs| prefs.hit_levels = local)?;
                } else {
                    s.hit_levels.set(group, Some(value)).map_err(anyhow::Error::msg)?;
                }
            }
            Setting::Guide => s.controls.guide = volume(s.controls.guide),
            Setting::OutputDevice => return self.perform(Action::Page(Page::Outputs), reverse, None),
            Setting::MusicLoading | Setting::MusicCache => {
                self.adjust_loading(key, reverse, picked);
                return Ok(());
            }
            Setting::CalibrationTarget => match picked.and_then(|index| CHOICES.calibration_targets.get(index)) {
                Some(target) => s.outputs.group = target.id,
                None => s.outputs.advance(reverse),
            },
            Setting::Offset | Setting::ChartOffset => {
                let limit = CHOICES.offset_limit_ms;
                let current = if key == Setting::Offset {
                    s.output_offset_ms()
                } else {
                    self.library.chart_offset()
                };
                let value = fraction.map_or_else(
                    || (current + if reverse { -5 } else { 5 }).clamp(-limit, limit),
                    offset_at,
                );
                if key == Setting::ChartOffset {
                    return self.set_chart_offset(value);
                }
                s.set_output_offset(value);
            }
            Setting::FrameRate => s.fps = choose(&CHOICES.fps, s.fps, reverse, picked),
            Setting::Vsync => s.vsync.0 = choose(&VSYNC_MODES, s.vsync.0, reverse, picked),
            Setting::Renderer => s.renderer = choose(&Backend::options(), s.renderer, reverse, picked),
            Setting::Compatibility => s.compatibility = !s.compatibility,
            Setting::Monitor => s.monitor = !s.monitor,
            Setting::Effects => s.set_effects(!s.layers.effects, s.screen_effects_enabled()),
            Setting::ScreenEffects => s.set_effects(s.layers.effects, !s.screen_effects_enabled()),
            Setting::Trails => s.layers.contacts = !s.layers.contacts,
            Setting::Hud => s.hud = !s.hud,
            Setting::Video => s.video = !s.video,
            Setting::SkipVideo => self.edit_view(|prefs| {
                prefs.skip_video = Some(!prefs.skip_video.unwrap_or(false));
            })?,
            Setting::Brightness => {
                let local = self.library.overrides().brightness;
                let value = (100.0 * f64::from(volume((local.unwrap_or(s.brightness) / 100.0) as f32))).round();
                if local.is_some() {
                    self.edit_view(|prefs| prefs.brightness = Some(value))?;
                } else {
                    s.brightness = value;
                }
            }
            Setting::Wave => s.wave = !s.wave,
            Setting::Density => s.density = !s.density,
            Setting::Zoom => {
                // Zooming keeps the playhead in view, which needs the player, so it goes the zoom button's way.
                self.picked = picked;
                return self.perform(Action::Zoom, reverse, None);
            }
            Setting::Hide => s.hide = !s.hide,
            Setting::InputMarkers => s.input_markers = !s.input_markers,
            Setting::DoublePause => s.double_pause = !s.double_pause,
            Setting::ReduceMotion => s.reduce_motion = !s.reduce_motion,
            Setting::RingFlicks => view_choice!(ring_flicks, ring_flicks, remap_layout),
            Setting::RingDrags => view_choice!(ring_drags, ring_drags, remap_layout),
            Setting::RingLanes => view_choice!(ring_lanes, ring_lanes, remap_layout),
            Setting::RingRotation => view_choice!(ring_rotation, ring_rotation, remap_layout),
            Setting::RingMirror => view_choice!(ring_mirror, mirror, remap_layout),
            Setting::SlideStyle => view_choice!(slide_style, slide_style, remap_layout),
            Setting::PathFlick => view_choice!(path_flick, path_flick, remap_layout),
            Setting::DragFlick => view_choice!(drag_flick, drag_flick, remap_layout),
            Setting::RingGrade => view_choice!(ring_grade, ring_grade),
            Setting::LineGrade => view_choice!(line_grade, line_grade),
            Setting::PerfectLabel => view_choice!(perfect_label, perfect_label),
            Setting::BreakLabel => view_choice!(break_label, break_label),
            Setting::HoldLabel => view_choice!(hold_label, hold_label),
            Setting::NoteFilter => view_choice!(note_filter, ring_filter),
            Setting::TouchFilter => view_choice!(touch_filter, ring_filter),
            Setting::SlideFilter => view_choice!(slide_filter, ring_filter),
            Setting::BreakFilter => view_choice!(break_filter, ring_filter),
            Setting::FastLate => view_choice!(fast_late, ring_filter),
            Setting::BreakFastLate => view_choice!(break_fast_late, ring_filter),
            Setting::LineFilter => view_choice!(line_filter, line_filter),
            Setting::LineFade => view_choice!(line_fade, line_fade),
            Setting::AreaFeedback => view_choice!(area_feedback, area_feedback),
            Setting::TouchRadius => view_choice!(touch_radius, touch_radius),
            Setting::SensorStyle => view_choice!(sensor_style, sensor_style),
            Setting::RingPrimary => view_choice!(ring_primary, ring_meters),
            Setting::RingSecondary => view_choice!(ring_secondary, ring_meters),
            Setting::RingCenter => view_choice!(ring_center, ring_meters),
            Setting::SlideSpacing => view_choice!(slide_spacing, slide_spacing),
            Setting::LineIndicator => view_choice!(line_indicator, line_indicator),
            Setting::LineMirror => view_choice!(line_mirror, mirror),
            Setting::LineAspect => view_choice!(line_aspect, line_aspect),
            Setting::CoverBlur => view_choice!(cover_blur, cover_blur),
            Setting::Feedback { ring, key } => {
                let prefs = self.library.overrides();
                let (local, global) = if ring {
                    (prefs.ring_feedback, &mut s.ring_feedback)
                } else {
                    (prefs.line_feedback, &mut s.line_feedback)
                };
                let old = local.get(key).or_else(|| global.get(key)).unwrap_or(key.initial());
                let (min, max) = key.range();
                let value = if key.is_switch() {
                    if old == 0 { 100 } else { 0 }
                } else if let Some(at) = fraction {
                    min + (at.clamp(0.0, 1.0) * f64::from(max - min)).round() as u8
                } else {
                    let step = key.step();
                    old.saturating_add_signed(if reverse { -step } else { step })
                        .clamp(min, max)
                };
                if local.get(key).is_some() {
                    self.edit_view(|prefs| {
                        let target = if ring {
                            &mut prefs.ring_feedback
                        } else {
                            &mut prefs.line_feedback
                        };
                        target.set(key, Some(value));
                    })?;
                } else {
                    global.set(key, Some(value));
                }
                return Ok(());
            }
            Setting::OuterDistance | Setting::InnerDistance => {
                let outer = key == Setting::OuterDistance;
                let prefs = self.library.overrides();
                let (local, global) = if outer {
                    (prefs.outer_distance, &mut s.outer_distance)
                } else {
                    (prefs.inner_distance, &mut s.inner_distance)
                };
                let value = (100.0 * volume(f32::from(local.unwrap_or(*global)) / 100.0)).round() as u8;
                if local.is_none() {
                    *global = value;
                } else if outer {
                    self.edit_view(|prefs| prefs.outer_distance = Some(value))?;
                } else {
                    self.edit_view(|prefs| prefs.inner_distance = Some(value))?;
                }
                return Ok(());
            }
            Setting::TouchLine => view_toggle!(touch_line),
            Setting::BreakFlick => view_toggle!(break_flick),
            Setting::AllBreak => view_toggle!(all_break),
            Setting::AllEx => view_toggle!(all_ex),
            Setting::AllTouch => view_toggle!(all_touch),
        }
        if matches!(
            key,
            Setting::Brightness | Setting::Video | Setting::SkipVideo | Setting::Compatibility
        ) {
            self.release_disabled_videos();
        }
        if key == Setting::Renderer && !self.profile.live_renderer() {
            self.tell(self.t("下次启动时尝试所选后端", "The selection applies on the next launch."));
        } else if key == Setting::Compatibility && self.settings.compatibility {
            self.tell(self.t(
                "兼容模式已暂停视频、打击特效、屏幕特效与触摸轨迹",
                "Compatibility mode pauses video, hit and screen effects, and contacts.",
            ));
        }
        Ok(())
    }
}

// Resolve transport changes against what the user actually heard, then start
// the new output revision on the wall clock. Keeping the previous device lag
// in its timestamp would accumulate another buffer of delay on every seek.
fn rebase(player: &mut urg_client::Player, audible: f64, wall: f64, output: Option<NonZeroU32>) {
    if player.transport().is_playing() {
        let playing = player.is_playing(audible);
        player.pause(audible);
        if playing {
            player.play(wall);
            if let Some(hz) = output {
                player.use_sample_clock(hz);
            }
        }
    }
}

fn pick_preview<T: Copy + PartialEq>(
    choices: &[urg_client::choices::PreviewChoice<T>],
    current: T,
    reverse: bool,
    picked: Option<usize>,
) -> T {
    let index = choices.iter().position(|item| item.id == current).unwrap_or(0);
    let next = picked
        .filter(|&i| i < choices.len())
        .unwrap_or_else(|| cycle(index, choices.len(), reverse));
    choices[next].id
}

pub fn next<T: Copy + PartialEq>(items: &[T], current: T, reverse: bool) -> T {
    let i = items.iter().position(|v| *v == current).unwrap_or(0);
    items[cycle(i, items.len(), reverse)]
}

/// The item a drop-down list picked, or else the one after `current`, before it when `reverse`.
pub fn choose<T: Copy + PartialEq>(items: &[T], current: T, reverse: bool, picked: Option<usize>) -> T {
    picked
        .and_then(|index| items.get(index).copied())
        .unwrap_or_else(|| next(items, current, reverse))
}

/// The timeline zooms, the same as the web player's `ZOOM_LEVELS`.
/// How long the controls stay after the last input once playback runs, as on the web player (D831).
pub const CONTROLS_LINGER: f64 = 3.0;
pub const ZOOM_LEVELS: [f64; 5] = [1.0, 2.0, 4.0, 8.0, 16.0];
pub const LANGUAGES: [Language; 2] = [Language::Chinese, Language::English];
pub const VSYNC_MODES: [VSync; 4] = [VSync::On, VSync::Off, VSync::Adaptive, VSync::Fast];

pub fn cycle(i: usize, len: usize, reverse: bool) -> usize {
    (i + if reverse { len - 1 } else { 1 }) % len
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use urg_client::Player;

    #[test]
    fn disabling_video_retires_only_its_own_media_warning() -> Result<()> {
        let mut model = Model::new(&Options::try_parse_from([
            "urg-player",
            "--demo",
            "adx",
            "--language",
            "en",
        ])?)?;
        model.settings.video = false;
        let set_video_error = |model: &mut Model| -> Result<()> {
            let song = model.song.as_mut().context("demo")?;
            song.movie = Some(crate::movie::Movie::new(Arc::from(&b"unsupported movie"[..]), false));
            song.issues.video = Some(crate::movie::Issue::Decode);
            let detail = song.issues.message(model.settings.language).context("video warning")?;
            model.show_notice(detail, NoticeScope::Media);
            Ok(())
        };
        set_video_error(&mut model)?;
        assert!(model.movie_frame(0.0, false).is_none());
        assert!(model.notice.is_none(), "{:?}", model.notice);
        set_video_error(&mut model)?;
        model.tell("Independent warning");
        assert!(model.movie_frame(0.0, false).is_none());
        assert_eq!(
            model.notice.as_ref().context("retained warning")?.0,
            "Independent warning"
        );
        Ok(())
    }

    #[test]
    fn leaving_device_setup_for_the_library_or_another_song_releases_the_music_cursor() -> Result<()> {
        let mut model = Model::new(&Options::try_parse_from(["urg-player", "--demo", "adx"])?)?;
        let song = model.song.as_ref().context("demo")?;
        model.device_track = song.track()?;
        let input = song.input.clone();
        assert!(model.device_track.is_some());
        model.apply(Action::Page(Page::Library), false, None)?;
        assert!(model.device_track.is_none());

        model.device_track = model.song.as_ref().context("demo")?.track()?;
        assert!(model.device_track.is_some());
        model.open(input, None, None)?;
        assert!(model.device_track.is_none());

        model.device_track = model.song.as_ref().context("demo")?.track()?;
        assert!(model.device_track.is_some());
        model.pause();
        assert!(model.device_track.is_none());
        Ok(())
    }

    #[test]
    fn missing_and_damaged_music_leave_a_localized_chart_preview_with_cues() -> Result<()> {
        let mut model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
        let missing = Input {
            name: "chart.json".into(),
            bytes: Arc::from(include_bytes!("../../../../tests/samples/rpe/features/chart.json").as_slice()),
            attachments: Vec::new(),
            sample: None,
            format: None,
            level: None,
        };
        model.open(missing, None, None)?;
        let text = &model.notice.as_ref().context("missing media")?.0;
        assert!(
            text.contains("Music unavailable") && text.contains("Chart preview"),
            "{text}"
        );
        assert!(text.contains("Artwork") && !text.contains("Silent"), "{text}");
        assert!(!text.contains("Video"), "{text}");

        model.settings.language = Language::Chinese;
        let damaged = Input {
            name: "maidata.txt".into(),
            bytes: Arc::from(b"&inote_5=(120){4}1,2,3,E".as_slice()),
            attachments: ["track.ogg", "bg.png", "pv.mp4"]
                .into_iter()
                .map(|name| (name.into(), Arc::from(b"broken".as_slice())))
                .collect(),
            sample: None,
            format: None,
            level: None,
        };
        model.open(damaged, None, None)?;
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while Instant::now() < deadline {
            model.poll();
            assert!(model.movie_frame(0.25, false).is_none());
            if !model.artwork.busy() && model.notice.as_ref().is_some_and(|(s, _)| s.contains("视频")) {
                break;
            }
            std::thread::yield_now();
        }
        let text = &model.notice.as_ref().context("damaged media")?.0;
        for part in ["音乐不可用", "仍可看谱", "曲绘", "视频"] {
            assert!(text.contains(part), "{text}");
        }
        assert!(!text.contains("无声"), "{text}");
        assert!(!text.chars().any(|c| c.is_ascii_alphabetic()), "{text}");
        let song = model.song.as_mut().context("song")?;
        assert!(song.cover.is_none() && song.audio.is_none());
        song.player.seek(0.0, 0.5)?;
        assert_eq!(song.player.transport().position(0.0).position, 0.5);
        song.player.play(0.0);
        let mut mixer = urg_client::audio::Mixer::new(song.track()?, 8000)?;
        mixer.apply(Plan::new(&song.player, model.settings.controls), 0.0)?;
        let mut frames = [[0.0; 2]; 512];
        mixer.render(&mut frames)?;
        assert!(frames.iter().any(|s| s[0].abs() > 0.001));
        model.open(Input::demo(Sample::Adx), None, None)?;
        model.poll();
        assert!(model.notice.is_none());
        Ok(())
    }

    #[test]
    fn opening_a_song_does_not_wait_for_artwork_or_inherit_a_previous_decode() -> Result<()> {
        use image::{ImageFormat, Rgba};
        use std::io::Cursor;

        let mut model = Model::new(&Options::try_parse_from(["urg-player", "--language", "en"])?)?;
        let mut input = Input {
            name: "maidata.txt".into(),
            bytes: Arc::from(b"&inote_5=(120){4}1,2,3,E".as_slice()),
            attachments: vec![("bg.png".into(), Arc::from(b"not an image".as_slice()))],
            sample: None,
            format: None,
            level: None,
        };
        model.open(input.clone(), None, None)?;
        model.poll();
        assert!(model.artwork.busy());
        let expected = Rgba([7, 12, 150, 255]);
        let mut png = Cursor::new(Vec::new());
        RgbaImage::from_pixel(4, 4, expected).write_to(&mut png, ImageFormat::Png)?;
        input.attachments[0].1 = Arc::from(png.into_inner());
        model.open(input, None, None)?;
        assert!(model.song.as_ref().context("song")?.cover.is_none());
        assert!(model.song.as_ref().context("song")?.has_cover_slot());
        let notice = model.notice.clone();
        let deadline = Instant::now() + std::time::Duration::from_secs(5);
        while Instant::now() < deadline && model.song.as_ref().context("song")?.cover.is_none() {
            model.poll();
            std::thread::yield_now();
        }
        let cover = model
            .song
            .as_ref()
            .and_then(|s| s.cover.as_ref())
            .context("new artwork")?;
        assert_eq!(*cover.original.get_pixel(0, 0), expected);
        assert_eq!(model.notice, notice);
        assert!(model.artwork.sample.is_none());
        assert!(!model.artwork.busy());
        Ok(())
    }

    #[test]
    fn a_loop_press_replaces_the_prompt_when_finishing_or_cancelling_a_pair() -> Result<()> {
        let mut model = Model::new(&Options::try_parse_from([
            "urg-player",
            "--demo",
            "adx",
            "--language",
            "en",
        ])?)?;
        for (at, message) in [
            (3.0, "A set. Press L again to set B."),
            (3.0, "A cleared"),
            (3.0, "A set. Press L again to set B."),
            (2.0, "Loop enabled"),
            (2.25, "Loop cleared"),
        ] {
            model.song.as_mut().context("demo")?.player.seek(0.0, at)?;
            model.apply(Action::Loop, false, None)?;
            assert_eq!(model.notice.as_ref().context("loop message")?.0, message);
            let player = &model.song.as_ref().context("demo")?.player;
            assert_eq!(player.transport().loop_range().is_some(), message == "Loop enabled");
        }
        Ok(())
    }

    #[test]
    fn output_interruption_pauses_the_audible_loop_until_explicit_resume() -> Result<()> {
        let mut model = Model::new(&Options::try_parse_from([
            "urg-player",
            "--demo",
            "adx",
            "--language",
            "en",
        ])?)?;
        let player = &mut model.song.as_mut().context("demo")?.player;
        player.set_loop(1.0, Some((0.25, 1.25)))?;
        player.seek(1.0, 0.75)?;
        player.set_rate(1.0, 2.0)?;
        player.bookmarks_mut().add(0.5, "test")?;
        player.play(1.0);
        model.plan = Some(Plan::new(player, Controls::default()));
        model.output_failure(1.375, OutputInterrupted.into());
        assert!(model.notice.as_ref().is_some_and(|(msg, _)| msg.contains("press Play")));
        assert!(model.plan.is_none());
        let player = &mut model.song.as_mut().context("demo")?.player;
        assert!(!player.is_playing(10.0));
        assert_eq!(player.transport().position(10.0).position, 0.5);
        assert_eq!(player.bookmarks().list()[0].position, 0.5);
        assert!(player.transport().loop_range().is_some());
        player.play(10.0);
        assert_eq!(player.transport().position(10.125).position, 0.75);
        Ok(())
    }

    #[test]
    fn an_unavailable_track_keeps_silent_preview_without_leaking_paths() -> Result<()> {
        let mut model = Model::new(&Options::try_parse_from([
            "urg-player",
            "--demo",
            "adx",
            "--language",
            "en",
        ])?)?;
        let player = &mut model.song.as_mut().context("demo")?.player;
        player.seek(1.0, 0.25)?;
        player.play(1.0);
        model.output_failure(1.125, anyhow::anyhow!("error in /home/private/a.wav"));
        assert!(model.is_playing());
        let message = &model.notice.as_ref().context("notice")?.0;
        assert!(message.starts_with("Silent preview"));
        assert!(!message.contains("private"));
        assert_eq!(
            model
                .song
                .as_ref()
                .context("demo")?
                .player
                .transport()
                .position(0.0)
                .position,
            0.375
        );
        Ok(())
    }

    #[test]
    fn rebasing_to_a_device_keeps_score_and_video_on_the_first_sample_of_the_lap() -> Result<()> {
        let mut player = Player::read(b"&first=0.125125\n&inote_5=(480){4}1,2,3,4,E\n", None, None)?;
        let (a, b) = (1001.0 / 8000.0, 2007.0 / 8000.0);
        player.begin_loop(0.0, b, a)?;
        player.set_rate(0.0, 2.0)?;
        player.play(0.0);
        let start = 123.4;
        rebase(&mut player, 0.0, start, NonZeroU32::new(48000));
        let wall = start + 6036.0 / 48000.0;
        let sample = player.sample(wall, None, 0.0);
        assert_eq!((sample.at, sample.visual), (a, a));
        assert_eq!(player.transport().position(wall).laps, 2);
        assert_eq!(player.view().demo().at(sample.visual).combo, 1);
        assert_eq!(player.sample(wall, None, -0.05).visual, a);
        assert_eq!(player.sample(wall, None, 0.1).visual, b.next_down());

        // Lose the device on the same boundary, then continue from the last audible position.
        rebase(&mut player, wall, 124.0, None);
        assert_eq!(player.sample(124.0, None, 0.0).at, a);
        assert!(player.is_playing(124.0));
        Ok(())
    }

    #[test]
    fn reopening_a_stream_preserves_the_audible_loop_across_a_long_gap() -> Result<()> {
        let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,2,3,4,E", None, None)?;
        player.set_loop(1.0, Some((0.25, 1.25)))?;
        player.seek(1.0, 0.75)?;
        player.set_rate(1.0, 2.0)?;
        player.bookmarks_mut().add(0.5, "test")?;
        player.play(1.0);

        rebase(&mut player, 1.375, 3.5, None);
        assert!(player.is_playing(3.5));
        assert_eq!(player.transport().position(3.5).position, 0.5);
        assert_eq!(player.transport().position(3.625).position, 0.75);
        assert_eq!(player.transport().position(4.0).position, 0.5);
        assert_eq!(player.bookmarks().list()[0].position, 0.5);
        Ok(())
    }

    #[test]
    fn a_fresh_device_anchor_does_not_accumulate_previous_buffer_delays() -> Result<()> {
        let mut player = Player::read(b"&first=0\n&inote_5=(120){4}1,2,3,E", None, None)?;
        player.play(0.0);
        for index in 1..100 {
            let wall = f64::from(index) * 0.25;
            let audible = wall - 0.05;
            player.seek(audible, 0.5)?;
            rebase(&mut player, audible, wall, None);
            assert_eq!(player.sample(wall, None, 0.0).at, 0.5);
            assert!((player.sample(wall + 0.1, None, 0.0).at - 0.6).abs() < 1e-8);
        }
        player.seek(25.0, player.end() - 0.01)?;
        rebase(&mut player, 25.0, 25.1, None);
        assert!(player.is_playing(25.1));
        rebase(&mut player, 25.2, 25.3, None);
        assert_eq!(player.sample(25.3, None, 0.0).at, player.end());
        assert!(!player.is_playing(25.3));
        Ok(())
    }
}
