//! Local chart preview shared by the desktop and browser hosts.
//!
//! Keep one immutable source, two lazily prepared playfields for one difficulty, and one transport.
//! Rendering is a query at a song position. Neither drawing nor switching the view advances the clock.

pub mod exchange;
pub mod stage;
mod view;
#[cfg(target_arch = "wasm32")]
mod web;

use thiserror::Error;
use urg_converter::Options;
use urg_playback::{Bookmarks, LoopRange, NoteIndex, PlaybackError, Timeline, Transport, Unit};
use urg_urc::PlayfieldKind;
use urg_wasm::{ApiError, Chart, Format};

pub use view::{Frame, Picture, Scene, View};

/// How long to keep a silent chart open after the last note, including its release effects.
const TAIL_SECONDS: f64 = 2.0;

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
}

/// A single opened file and its active preview. Host times are monotonic seconds.
pub struct Player {
    source: Chart,
    selection: Selection,
    transport: Transport,
    bookmarks: Bookmarks,
    preview: urg_renderer::Preview,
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
    fn new(source: &Chart, id: Option<&str>) -> Result<Self, PlayerError> {
        let chart = source.chart(id)?;
        let field = if chart.has_playfield(PlayfieldKind::Ring) {
            PlayfieldKind::Ring
        } else if chart.has_playfield(PlayfieldKind::Lines) {
            PlayfieldKind::Lines
        } else {
            return Err(PlayerError::NoPlayfield(chart.id.clone()));
        };
        // Use both native fields for the time bounds. Switching layouts never moves either endpoint.
        let notes = NoteIndex::new(chart);
        Ok(Self {
            id: chart.id.clone(),
            timeline: Timeline::from_timing(&chart.timing),
            start: notes.spans().first().map_or(0.0, |note| note.start.min(0.0)),
            chart_end: notes.end().unwrap_or(0.0).max(0.0) + TAIL_SECONDS,
            active: View::prepare(source, &chart.id, field, &Options::default())?,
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
        let selection = Selection::new(&source, id)?;
        let transport = selection.transport()?;
        Ok(Self {
            source,
            selection,
            transport,
            bookmarks: Bookmarks::new(),
            preview: urg_renderer::Preview::default(),
        })
    }

    /// The immutable source file, including all difficulties and their media.
    pub fn source(&self) -> &Chart {
        &self.source
    }

    /// Selected difficulty ID.
    pub fn id(&self) -> &str {
        &self.selection.id
    }

    /// Open another difficulty on its original layout, paused, with fresh bookmarks and time bounds.
    ///
    /// # Errors
    ///
    /// An invalid selection does not interrupt the previous song.
    pub fn select(&mut self, id: &str) -> Result<(), PlayerError> {
        if self.id() != id {
            let selection = Selection::new(&self.source, Some(id))?;
            let mut transport = selection.transport()?;
            transport.set_rate(0.0, self.transport.rate())?;
            self.selection = selection;
            self.transport = transport;
            self.bookmarks = Bookmarks::new();
        }
        Ok(())
    }

    /// Active original or mapped layout.
    pub fn view(&self) -> &View {
        &self.selection.active
    }

    /// Switch layouts without touching playback, using the default conversion policy for a missing layout.
    ///
    /// # Errors
    ///
    /// A conversion failure leaves the current view and clock untouched.
    pub fn switch(&mut self, field: PlayfieldKind) -> Result<(), PlayerError> {
        self.switch_with(field, &Options::default())
    }

    /// Like [`Self::switch`], choosing the conversion policy. Native fields always take precedence.
    ///
    /// # Errors
    ///
    /// Reports a mapping or scene error without replacing a working view.
    pub fn switch_with(&mut self, field: PlayfieldKind, options: &Options) -> Result<(), PlayerError> {
        let selection = &mut self.selection;
        if selection.active.matches(field, options) {
            return Ok(());
        }
        if let Some(other) = &mut selection.other
            && other.matches(field, options)
        {
            std::mem::swap(&mut selection.active, other);
            return Ok(());
        }
        let next = View::prepare(&self.source, &selection.id, field, options)?;
        let previous = std::mem::replace(&mut selection.active, next);
        if previous.field() != field {
            selection.other = Some(previous);
        }
        Ok(())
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

    /// Start or resume. At the end, replay this difficulty only.
    pub fn play(&mut self, now: f64) {
        self.transport.play(now);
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
        self.transport.seek(now, seconds.max(self.start()))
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

    /// Whether to simulate perfect play and display its score and effects.
    pub fn is_auto(&self) -> bool {
        self.preview.is_auto
    }

    /// Toggle demonstration without changing the song position.
    pub fn set_auto(&mut self, enabled: bool) {
        self.preview.is_auto = enabled;
    }

    /// Approach multiplier for both layouts, independent of music speed.
    pub fn scroll_rate(&self) -> f64 {
        self.preview.scroll_rate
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
        Ok(())
    }

    /// Sample the current frame from the transport.
    pub fn frame(&self, now: f64) -> Frame {
        self.frame_at(self.transport.position(now).position)
    }

    /// Sample an explicit song time, for example the audible position of the host's output.
    pub fn frame_at(&self, seconds: f64) -> Frame {
        self.view().frame(seconds, self.transport.rate(), self.preview)
    }
}
