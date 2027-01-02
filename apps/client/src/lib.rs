//! Local chart preview shared by the desktop and browser hosts.
//!
//! Keep one immutable source, two lazily prepared playfields for one difficulty, and one transport.
//! Rendering is a query at a song position. Neither drawing nor switching the view advances the clock.

#[cfg(any(target_arch = "wasm32", feature = "desktop", test))]
mod accents;
pub mod attach;
#[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
pub mod audio;
pub mod backup;
pub mod calibration;
mod canvas;
pub mod choices;
pub mod cover;
pub mod diagnostics;
pub mod exchange;
mod gestures;
pub mod grades;
pub mod hud;
#[cfg(any(feature = "desktop", target_arch = "wasm32"))]
mod music_source;
pub mod performance;
pub mod screen;
pub mod skins;
mod slides;
pub mod stage;
pub mod videos;
mod view;
#[cfg(any(target_arch = "wasm32", all(test, feature = "desktop")))]
mod vorbis;
#[cfg(target_arch = "wasm32")]
mod web;

use std::sync::{Arc, Weak};

use thiserror::Error;
use urg_converter::Options;
use urg_playback::{Bookmarks, LoopRange, NoteIndex, PlaybackError, Timeline, Transport, Unit};
use urg_urc::PlayfieldKind;
use urg_wasm::{ApiError, Chart, Format};

pub use gestures::{GestureFrame, map_ring_gestures};
pub use slides::SlidePreview;
pub use view::{BUILT_IN_HITSOUNDS, Cue, Frame, MAX_HITSOUNDS, Picture, Scene, Sound, TouchPiece, View};

/// How long a video lasts, as its WebM or MP4 container declares, in seconds, or `None` when it does not say (D810).
#[cfg(any(feature = "desktop", target_arch = "wasm32", test))]
pub fn video_duration(bytes: &[u8]) -> Option<f64> {
    urg_video::webm::duration(bytes).or_else(|| urg_video::mp4::duration(bytes))
}

/// How long to keep a silent chart open after the last note, including its release effects.
const TAIL_SECONDS: f64 = 2.0;

/// Ignore a lagging media cursor once it is this far from the monotonic transport in wall seconds.
const MAX_OUTPUT_DRIFT: f64 = 0.14;

/// A single observation for all hosts. All positions are song seconds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// The uncorrected cue, bookmark and timeline position.
    pub at: f64,
    /// The position for the stage, video, visual effects and score.
    pub visual: f64,
    /// Whether a loop or song boundary prevented applying the full visual offset.
    /// Exclude such frames when estimating clock drift over repeated laps.
    pub visual_clipped: bool,
    /// How many song seconds to hold this frame before advancing it, at most until the next boundary.
    pub visual_wait: f64,
    /// Last valid visual position on this part of the timeline, even for an independently playing video.
    pub visual_end: f64,
    /// The media cursor belongs to a different lap, has stalled or is outside this part of the song.
    pub resync: bool,
}

/// A failed operation leaves the current preview usable.
#[derive(Debug, Error)]
pub enum PlayerError {
    /// Reading the file, selecting a difficulty or building a scene failed.
    #[error(transparent)]
    Chart(#[from] ApiError),
    /// Invalid time, speed or loop.
    #[error(transparent)]
    Playback(#[from] PlaybackError),
    /// The difficulty does not contain a previewable layout.
    #[error("chart {0} has no playfield")]
    NoPlayfield(String),
    /// Note approach speed must be positive and finite.
    #[error("invalid note scroll rate {0}")]
    InvalidScrollRate(f64),
    /// A ring speed must be positive and finite.
    #[error("invalid ring note speed {0}")]
    InvalidRingSpeed(f64),
}

/// MajdataPlay's default tap and touch speed (D813).
pub const DEFAULT_RING_SPEED: f64 = 7.5;

/// Phira's `backgroundDim` when a package leaves it out.
pub const DEFAULT_BACKGROUND_DIM: f64 = 0.6;

/// Per-view choices captured together when preparing a new playfield on a worker.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PreviewLayout {
    /// How to fill in a missing playfield.
    pub mapping: Options,
    /// How to present Slide paths on a falling layout.
    pub slides: SlidePreview,
    /// Which falling gestures to keep when preparing a ring.
    pub gestures: urg_converter::RingGestures,
    /// Changes to ring notes, applied after conversion and before building the scene.
    pub ring: RingPreview,
    /// Modifiers for ring content, including a ring used as input to a falling conversion.
    pub mods: NoteMods,
}

/// Optional, composable note changes in the player's private preview.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct NoteMods {
    /// Mark ring notes and Slide tracks as Breaks.
    pub all_break: bool,
    /// Mark ring notes and Slide heads as EX.
    pub all_ex: bool,
    /// Turn pressable keys into Touches on the corresponding A sensors.
    pub all_touch: bool,
}

/// Changes to the preview's ring chart. The original package is never modified.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct RingPreview {
    /// Reflect ring keys and Touch areas before turning them.
    pub mirror: urg_library::local::Mirror,
    /// Turn by whole keys, including the paths of Slides.
    pub rotation: urg_library::local::RingRotation,
}

/// A single opened file and its active preview. Host times are monotonic seconds.
pub struct Player {
    // A stage can outlive the chart. Invalidate live Hold timing on discontinuities, including
    // forward seeks indistinguishable from a slow frame by song time alone.
    effect_run: Arc<()>,
    source: Arc<Chart>,
    selection: Selection,
    transport: Transport,
    bookmarks: Bookmarks,
    preview: urg_renderer::Preview,
    layout: PreviewLayout,
}

/// A difficulty and its immutable package, ready to prepare independently of the live player.
pub struct DifficultyRequest {
    source: Arc<Chart>,
    id: String,
    rate: f64,
    preview: urg_renderer::Preview,
    layout: PreviewLayout,
}

impl DifficultyRequest {
    /// Build a paused player using the rate and display options at the time of the request.
    ///
    /// # Errors
    ///
    /// Reports an unknown difficulty or an unusable playfield.
    pub fn prepare(self) -> Result<Player, PlayerError> {
        let mut next = Player::prepare(self.source, Some(&self.id))?;
        next.transport.set_rate(0.0, self.rate)?;
        next.preview = self.preview;
        next.selection.active.touch_counts.update(self.preview);
        next.layout = self.layout;
        Ok(next)
    }
}

/// Work for a host that wants to prepare a new layout while the current one keeps playing.
pub struct ViewRequest {
    source: Arc<Chart>,
    ring_score: Option<Arc<urg_gameplay::demo::Demo>>,
    id: String,
    field: PlayfieldKind,
    layout: PreviewLayout,
}

impl ViewRequest {
    /// Build the native or mapped view from the immutable package. May run on another thread.
    ///
    /// # Errors
    ///
    /// Reports the same mapping and scene errors as [`Player::switch`].
    pub fn prepare(self) -> Result<PreparedView, PlayerError> {
        let view = View::prepare(&self.source, &self.id, self.field, &self.layout, self.ring_score)?;
        Ok(PreparedView {
            source: Arc::downgrade(&self.source),
            id: self.id,
            view,
        })
    }
}

/// A completed layout, bound to the original package and difficulty without retaining its media.
pub struct PreparedView {
    source: Weak<Chart>,
    id: String,
    view: View,
}

impl PreparedView {
    /// Access the view before installation, e.g. to prepare its timeline density.
    pub fn view(&self) -> &View {
        &self.view
    }
}

struct Selection {
    id: String,
    timeline: Timeline,
    start: f64,
    chart_end: f64,
    active: View,
    other: Option<View>,
}

impl Selection {
    // A conversion can reuse the existing ring timeline, even on a background preparation thread.
    // Changing note modifiers while viewing generated lanes invalidates that specific timeline.
    fn ring_score(&self, mods: NoteMods) -> Option<Arc<urg_gameplay::demo::Demo>> {
        std::iter::once(&self.active)
            .chain(self.other.as_ref())
            .find_map(|view| view.ring_score(mods))
    }

    fn new(source: &Chart, id: Option<&str>) -> Result<Self, PlayerError> {
        let chart = source.chart(id)?;
        let field = if chart.has_playfield(PlayfieldKind::Ring) {
            PlayfieldKind::Ring
        } else if chart.has_playfield(PlayfieldKind::Lines) {
            PlayfieldKind::Lines
        } else {
            return Err(PlayerError::NoPlayfield(chart.id.clone()));
        };
        let active = View::prepare(source, &chart.id, field, &PreviewLayout::default(), None)?;
        // The initial view already indexed one native field. Include the other only if it exists,
        // so a later switch never moves either endpoint, even with an empty or all-fake field.
        let other = match field {
            PlayfieldKind::Ring => PlayfieldKind::Lines,
            PlayfieldKind::Lines => PlayfieldKind::Ring,
        };
        let extra = NoteIndex::for_playfield(chart, other);
        let mut start = 0.0_f64;
        let mut end = 0.0_f64;
        for notes in std::iter::once(active.notes()).chain(extra.as_ref()) {
            if let Some(first) = notes.spans().first() {
                start = start.min(first.start);
            }
            if let Some(last) = notes.end() {
                end = end.max(last);
            }
        }
        Ok(Self {
            id: chart.id.clone(),
            timeline: Timeline::from_timing(&chart.timing),
            start,
            chart_end: end + TAIL_SECONDS,
            active,
            other: None,
        })
    }

    fn transport(&self) -> Result<Transport, PlaybackError> {
        let mut transport = Transport::new();
        transport.set_length(0.0, Some(self.chart_end))?;
        transport.seek(0.0, self.start)?;
        Ok(transport)
    }
}

impl Player {
    /// Open the playable files in the package. A separately embedded round-trip source is for editing only.
    ///
    /// # Errors
    ///
    /// Reports a read error, an unknown difficulty or an unusable playfield.
    pub fn read(bytes: &[u8], format: Option<Format>, id: Option<&str>) -> Result<Self, PlayerError> {
        Self::open(Chart::read_as_written(bytes, format, None, true)?, id)
    }

    /// Open an already parsed local file, with any sidecar resources attached by the host.
    ///
    /// # Errors
    ///
    /// Reports an unknown difficulty or an unusable playfield.
    pub fn open(source: Chart, id: Option<&str>) -> Result<Self, PlayerError> {
        Self::prepare(Arc::new(source), id)
    }

    fn prepare(source: Arc<Chart>, id: Option<&str>) -> Result<Self, PlayerError> {
        let selection = Selection::new(&source, id)?;
        let transport = selection.transport()?;
        Ok(Self {
            effect_run: Arc::new(()),
            source,
            selection,
            transport,
            bookmarks: Bookmarks::new(),
            preview: urg_renderer::Preview::default(),
            layout: PreviewLayout::default(),
        })
    }

    /// The immutable source file, including all difficulties and their media.
    pub fn source(&self) -> &Chart {
        &self.source
    }

    /// The overlay over the background at `dim`, scaled so that Phira's default of
    /// [`DEFAULT_BACKGROUND_DIM`] keeps the player's usual shade (D797).
    pub fn background_shade(dim: Option<f64>, usual: f64) -> f64 {
        dim.map_or(usual, |dim| (dim / DEFAULT_BACKGROUND_DIM * usual).clamp(0.0, 1.0))
    }

    /// How dark a Phira package asks the background to be drawn, from 0 for not at all to 1 for black, as its
    /// information file's `backgroundDim` says (D797).
    pub fn background_dim(&self) -> Option<f64> {
        let info = self.source.document().metadata.extensions.object("pez")?;
        let dim = info.get("backgroundDim")?.as_f64()?;
        dim.is_finite().then_some(dim.clamp(0.0, 1.0))
    }

    /// Selected difficulty ID.
    pub fn id(&self) -> &str {
        &self.selection.id
    }

    /// Prepare a paused preview sharing this immutable package. The host can validate new
    /// media and timing before replacing the live preview. Rate and display options carry
    /// over, but the layout, loop, bookmarks and time bounds start fresh even for the same ID.
    ///
    /// # Errors
    ///
    /// Reports an unknown difficulty or an unusable playfield.
    pub fn for_difficulty(&self, id: &str) -> Result<Self, PlayerError> {
        self.begin_difficulty(id).prepare()
    }

    /// Capture the input for [`Self::for_difficulty`] without building the new view yet.
    /// A host may send the request to a worker and discard a superseded result.
    #[must_use]
    pub fn begin_difficulty(&self, id: &str) -> DifficultyRequest {
        DifficultyRequest {
            source: self.source.clone(),
            id: id.to_owned(),
            rate: self.transport.rate(),
            preview: self.preview,
            layout: self.layout,
        }
    }

    /// Open another difficulty on its original layout, paused, with fresh bookmarks and time bounds.
    ///
    /// # Errors
    ///
    /// An invalid selection does not interrupt the previous song.
    pub fn select(&mut self, id: &str) -> Result<(), PlayerError> {
        if self.id() != id {
            *self = self.for_difficulty(id)?;
        }
        Ok(())
    }

    /// Active original or mapped layout.
    pub fn view(&self) -> &View {
        &self.selection.active
    }

    /// Choose the layout for the next switch. A prepared view remains visible until its replacement is ready.
    pub fn set_layout(&mut self, layout: PreviewLayout) {
        self.layout = layout;
    }

    /// Whether the shown layout needs rebuilding to match the current preview settings.
    pub fn needs_remap(&self) -> bool {
        !self.view().matches(self.view().field(), &self.layout)
    }

    /// How a missing layout is approximated from the other one. The views already prepared keep theirs until the
    /// next switch; [`Self::switch`] and [`Self::begin_switch`] then prepare a view with these options (D800).
    pub fn set_mapping(&mut self, mapping: Options) {
        self.layout.mapping = mapping;
    }

    /// Choose the independent actions for a generated ring on the next layout switch.
    /// Authored layouts and the conversion options used for export are not changed.
    pub fn set_ring_gestures(&mut self, gestures: urg_converter::RingGestures) {
        self.layout.gestures = gestures;
    }

    /// Choose how to show a ring slide when a missing falling layout is prepared on the next switch.
    /// File conversion and authored playfields are unaffected.
    pub fn set_slide_preview(&mut self, slides: SlidePreview) {
        self.layout.slides = slides;
    }

    /// The requested approach to slide previews, including changes still waiting for a switch.
    pub fn slide_preview(&self) -> SlidePreview {
        self.layout.slides
    }

    /// The options [`Self::set_mapping`] chose.
    pub fn mapping(&self) -> &Options {
        &self.layout.mapping
    }

    /// Switch layouts without touching playback, using the mapping options for a missing layout.
    ///
    /// # Errors
    ///
    /// A conversion failure leaves the current view and clock untouched.
    pub fn switch(&mut self, field: PlayfieldKind) -> Result<(), PlayerError> {
        let mapping = self.layout.mapping;
        self.switch_with(field, &mapping)
    }

    /// Like [`Self::switch`], choosing the conversion policy. Native fields always take precedence.
    ///
    /// # Errors
    ///
    /// Reports a mapping or scene error without replacing a working view.
    pub fn switch_with(&mut self, field: PlayfieldKind, options: &Options) -> Result<(), PlayerError> {
        let layout = PreviewLayout {
            mapping: *options,
            ..self.layout
        };
        if !self.switch_cached(field, &layout) {
            let view = View::prepare(
                &self.source,
                &self.selection.id,
                field,
                &layout,
                self.selection.ring_score(layout.mods),
            )?;
            self.install_view(view);
        }
        Ok(())
    }

    /// Switch immediately if the default layout is already cached. Otherwise keep displaying the
    /// current view and return work for [`ViewRequest::prepare`]. The host can discard a superseded request.
    #[must_use]
    pub fn begin_switch(&mut self, field: PlayfieldKind) -> Option<ViewRequest> {
        let layout = self.layout;
        if self.switch_cached(field, &layout) {
            return None;
        }
        Some(ViewRequest {
            source: self.source.clone(),
            ring_score: self.selection.ring_score(layout.mods),
            id: self.selection.id.clone(),
            field,
            layout: self.layout,
        })
    }

    /// Install a completed layout without touching the current playback clock or controls.
    /// Returns false and leaves the player unchanged for another package or difficulty.
    #[must_use]
    pub fn finish_switch(&mut self, ready: PreparedView) -> bool {
        if ready.id != self.selection.id || !ready.source.ptr_eq(&Arc::downgrade(&self.source)) {
            return false;
        }
        self.install_view(ready.view);
        true
    }

    fn switch_cached(&mut self, field: PlayfieldKind, layout: &PreviewLayout) -> bool {
        let selection = &mut self.selection;
        if selection.active.matches(field, layout) {
            return true;
        }
        if let Some(other) = &mut selection.other
            && other.matches(field, layout)
        {
            std::mem::swap(&mut selection.active, other);
            selection.active.touch_counts.update(self.preview);
            self.effect_run = Arc::new(());
            return true;
        }
        false
    }

    fn install_view(&mut self, mut next: View) {
        next.touch_counts.update(self.preview);
        self.effect_run = Arc::new(());
        let selection = &mut self.selection;
        let field = next.field();
        let previous = std::mem::replace(&mut selection.active, next);
        if previous.field() != field {
            selection.other = Some(previous);
        }
    }

    /// Beat, measure and tempo map of the selected difficulty.
    pub fn timeline(&self) -> &Timeline {
        &self.selection.timeline
    }

    /// Bookmarks for the current local preview.
    pub fn bookmarks(&self) -> &Bookmarks {
        &self.bookmarks
    }

    /// Access the bookmark list to add, remove or restore marks.
    pub fn bookmarks_mut(&mut self) -> &mut Bookmarks {
        &mut self.bookmarks
    }

    /// Earliest seek position, including notes before music time zero.
    pub fn start(&self) -> f64 {
        self.selection.start
    }

    /// Last seek position, including music and the end of either original field.
    pub fn end(&self) -> f64 {
        self.transport.length().unwrap_or(self.selection.chart_end)
    }

    /// Extend the preview for a longer music track. Missing or shorter audio leaves the chart playable.
    ///
    /// # Errors
    ///
    /// Rejects a non-finite duration.
    pub fn set_audio_length(&mut self, now: f64, duration: Option<f64>) -> Result<(), PlaybackError> {
        if let Some(seconds) = duration
            && !seconds.is_finite()
        {
            return Err(PlaybackError::NotFinite(seconds));
        }
        let length = duration.unwrap_or(0.0).max(self.selection.chart_end);
        self.pause_at_end(now);
        self.transport.set_length(now, Some(length))
    }

    /// Current playback settings and position.
    pub fn transport(&self) -> &Transport {
        &self.transport
    }

    /// Whether playback is still moving, excluding the stopped end position.
    pub fn is_playing(&self, now: f64) -> bool {
        self.transport.is_playing() && !self.transport.position(now).has_ended
    }

    /// Resolve a host observation (lap number and media time) and a visual offset in wall seconds.
    ///
    /// Never let a stale audio sample undo a seek, advance a paused chart, or pull a new lap back to B.
    /// A seek beyond B opts out of the loop until the transport returns to a position before B.
    pub fn sample(&self, now: f64, audio: Option<(u64, f64)>, offset: f64) -> Sample {
        let head = self.transport.position(now);
        let position = head.position;
        if !self.transport.is_playing() || head.has_ended {
            return Sample {
                at: position,
                visual: position,
                visual_clipped: false,
                visual_wait: 0.0,
                visual_end: position,
                resync: false,
            };
        }
        let mut low = self.start();
        let mut high = self.end();
        if let Some(range) = self.transport.loop_range()
            && range.start() < high
        {
            if position < range.end() {
                high = high.min(range.end()).next_down();
                if position >= range.start() {
                    low = range.start();
                }
            } else {
                low = range.end();
            }
        }
        let rate = self.transport.rate();
        let output = audio.filter(|&(laps, time)| {
            laps == head.laps
                && position >= 0.0
                && time >= 0.0
                && (low..=high).contains(&time)
                && (position - time).abs() <= MAX_OUTPUT_DRIFT * rate
        });
        let at = output.map_or(position, |(_, time)| time);
        let correction = if offset.is_finite() { offset * rate } else { 0.0 };
        let target = at + correction;
        let visual = target.clamp(low, high);
        Sample {
            at,
            visual,
            visual_clipped: visual != target,
            visual_wait: (low - target).max(0.0).min(high - at),
            visual_end: high,
            resync: audio.is_some() && output.is_none(),
        }
    }

    /// Start or resume. At the end, replay this difficulty only.
    pub fn play(&mut self, now: f64) {
        self.transport.play_with_origin(now, self.start());
    }

    /// Follow a sample-based output during the current playback so loop boundaries
    /// match the mixer. Call after starting playback and again after a pause.
    pub fn use_sample_clock(&mut self, samples_per_second: std::num::NonZeroU32) {
        self.transport.use_sample_clock(samples_per_second);
    }

    /// Stop at the current position.
    pub fn pause(&mut self, now: f64) {
        self.transport.pause(now);
    }

    fn pause_at_end(&mut self, now: f64) {
        if self.transport.position(now).has_ended {
            self.transport.pause(now);
        }
    }

    /// Move to song seconds, clamping to the preview endpoints.
    ///
    /// # Errors
    ///
    /// Rejects a non-finite position.
    pub fn seek(&mut self, now: f64, seconds: f64) -> Result<(), PlaybackError> {
        if !seconds.is_finite() {
            return Err(PlaybackError::NotFinite(seconds));
        }
        self.pause_at_end(now);
        self.transport.seek(now, seconds.max(self.start()))?;
        self.effect_run = Arc::new(());
        Ok(())
    }

    /// Step in seconds, beats, measures or frames without changing the play/pause state.
    ///
    /// # Errors
    ///
    /// Reports a non-finite destination.
    pub fn step(&mut self, now: f64, unit: Unit, count: i32) -> Result<(), PlaybackError> {
        let position = self.transport.position(now).position;
        self.seek(now, self.timeline().step(position, unit, count))
    }

    /// Set playback speed, preserving the position and the note scroll setting.
    ///
    /// # Errors
    ///
    /// Rejects a non-positive or non-finite rate.
    pub fn set_rate(&mut self, now: f64, rate: f64) -> Result<(), PlaybackError> {
        self.transport.set_rate(now, rate)
    }

    /// Set or clear the preview loop. Both markers are clamped to the current preview.
    ///
    /// # Errors
    ///
    /// Rejects unordered, empty or non-finite ranges.
    pub fn set_loop(&mut self, now: f64, range: Option<(f64, f64)>) -> Result<(), PlaybackError> {
        let range = range
            .map(|(a, b)| {
                let checked = LoopRange::new(a, b)?;
                LoopRange::new(checked.start().max(self.start()), checked.end().min(self.end()))
            })
            .transpose()?;
        self.transport.set_loop(now, range)
    }

    /// Set a loop from two markers in either order and cue its earlier endpoint at the same instant.
    /// Playback stays paused if the user was inspecting the chart.
    ///
    /// # Errors
    ///
    /// Returns the errors of [`Self::set_loop`] without changing the current loop or position.
    pub fn begin_loop(&mut self, now: f64, first: f64, second: f64) -> Result<(), PlaybackError> {
        let (start, end) = if first > second {
            (second, first)
        } else {
            (first, second)
        };
        self.set_loop(now, Some((start, end)))?;
        self.seek(now, start)
    }

    /// Whether to simulate perfect play and display its score and effects.
    pub fn is_auto(&self) -> bool {
        self.preview.is_auto
    }

    /// Toggle demonstration without changing the song position.
    pub fn set_auto(&mut self, enabled: bool) {
        if self.preview.is_auto != enabled {
            self.effect_run = Arc::new(());
        }
        self.preview.is_auto = enabled;
        self.selection.active.touch_counts.update(self.preview);
    }

    /// Approach multiplier of the judgment-line layout, independent of music speed (D813).
    pub fn scroll_rate(&self) -> f64 {
        self.preview.scroll_rate
    }

    /// The ring's tap and touch speeds, as MajdataPlay's settings (D813): 7.5 each by default.
    pub fn ring_speeds(&self) -> [f64; 2] {
        [self.preview.tap_speed, self.preview.touch_speed].map(|speed| speed.unwrap_or(DEFAULT_RING_SPEED))
    }

    /// Change how fast ring notes approach, as MajdataPlay's tap and touch speeds, without rebuilding the scene or
    /// moving the clock (D813).
    ///
    /// # Errors
    ///
    /// Rejects speeds that are not finite or not above zero.
    pub fn set_ring_speeds(&mut self, [tap, touch]: [f64; 2]) -> Result<(), PlayerError> {
        for speed in [tap, touch] {
            if !speed.is_finite() || speed <= 0.0 {
                return Err(PlayerError::InvalidRingSpeed(speed));
            }
        }
        self.preview.tap_speed = Some(tap);
        self.preview.touch_speed = Some(touch);
        self.selection.active.touch_counts.update(self.preview);
        Ok(())
    }

    /// Change how fast notes approach without rebuilding the scene or moving the clock.
    ///
    /// # Errors
    ///
    /// Rejects non-positive or non-finite multipliers.
    pub fn set_scroll_rate(&mut self, rate: f64) -> Result<(), PlayerError> {
        if !rate.is_finite() || rate <= 0.0 {
            return Err(PlayerError::InvalidScrollRate(rate));
        }
        self.preview.scroll_rate = rate;
        self.selection.active.touch_counts.update(self.preview);
        Ok(())
    }

    /// Sample the current frame from the transport.
    pub fn frame(&self, now: f64) -> Frame {
        self.frame_at(self.transport.position(now).position)
    }

    /// Sample an explicit song time, for example the audible position of the host's output.
    pub fn frame_at(&self, seconds: f64) -> Frame {
        self.view().frame(
            seconds,
            self.transport.rate(),
            self.preview,
            Default::default(),
            None,
            None,
        )
    }
}
