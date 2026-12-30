//! Prepared layouts and deterministic frames for the two hosts.

use urg_converter::{Options, Report};
use urg_gameplay::demo::{Demo, State, Target};
use urg_gameplay::ring::Part;
use urg_playback::{AutoFingers, Finger, NoteIndex};
use urg_renderer::Preview;
use urg_renderer::lines::{DrawnEffect, LineScene};
use urg_renderer::ring::{RingFrame, RingScene};
use urg_urc::PlayfieldKind;
use urg_wasm::Chart;

use crate::PlayerError;
use crate::screen::Screen;

/// The two hosts play the same note onsets, even when judgment occurs on release.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    /// When to sound the note or slide path, in song seconds.
    pub start: f64,
    /// When the preview awards the judgment.
    pub judged: f64,
    /// Slide paths have a sound distinct from taps.
    pub is_path: bool,
}

/// Everything needed to paint one position. No time is accumulated between frames.
#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    /// Song seconds, including any time before the audio starts.
    pub seconds: f64,
    /// Layout-specific drawing data.
    pub picture: Picture,
    /// Presentation-only results, absent when auto play is off.
    pub demo: Option<State>,
}

/// The active layout sampled at a particular song time.
#[derive(Debug, Clone, PartialEq)]
pub enum Picture {
    /// Ring notes, paths and simulated contacts.
    Ring {
        /// Visible parts in drawing order.
        notes: RingFrame,
        /// Where the simulated hands are now.
        fingers: Vec<Finger>,
    },
    /// Animated judgment lines, notes and hit effects.
    Lines {
        /// The lines and their notes.
        field: urg_renderer::lines::Frame,
        /// Currently visible hit pulses.
        effects: Vec<DrawnEffect>,
    },
}

/// Renderer data prepared once per layout.
pub enum Scene {
    /// A ring with its simulated fingers.
    Ring {
        /// Geometry and timing of each note and slide.
        scene: Box<RingScene>,
        /// Simulated contact paths, also used for trails.
        fingers: AutoFingers,
    },
    /// A canvas with one or more animated judgment lines.
    Lines(Box<LineScene>),
}

/// One native or derived layout for the selected difficulty.
pub struct View {
    scene: Scene,
    demo: Demo,
    notes: NoteIndex,
    mapping: Option<(Options, Report)>,
    screen: Option<Screen>,
}

impl View {
    pub(super) fn prepare(
        source: &Chart,
        id: &str,
        field: PlayfieldKind,
        options: &Options,
    ) -> Result<Self, PlayerError> {
        let converted;
        let (file, mapping) = if source.chart(Some(id))?.has_playfield(field) {
            (source, None)
        } else {
            let (file, report) = source.convert_selected(field, options, Some(id.to_owned()))?;
            converted = file;
            (&converted, Some((*options, report)))
        };
        let chart = file.chart(Some(id))?;
        let missing = || PlayerError::NoPlayfield(id.to_owned());
        let demo = Demo::new(chart, field).ok_or_else(missing)?;
        let notes = NoteIndex::for_playfield(chart, field).ok_or_else(missing)?;
        let scene = match field {
            PlayfieldKind::Ring => Scene::Ring {
                scene: Box::new(file.ring_scene(Some(id), None, None)?),
                fingers: AutoFingers::new(chart),
            },
            // A layout approximated from a ring chart marks where its hovering Touches are judged (D793).
            PlayfieldKind::Lines => Scene::Lines(Box::new(
                file.line_scene(Some(id), None)?.with_offset_targets(mapping.is_some()),
            )),
        };
        let screen = Screen::of(source, source.document(), chart.timing.offset.to_f64());
        Ok(Self {
            scene,
            demo,
            notes,
            mapping,
            screen,
        })
    }

    pub(super) fn matches(&self, field: PlayfieldKind, options: &Options) -> bool {
        self.field() == field && self.mapping.as_ref().is_none_or(|(used, _)| used == options)
    }

    /// The package's screen effects, if it has any (D796).
    pub fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref()
    }

    /// Which layout is displayed.
    pub fn field(&self) -> PlayfieldKind {
        match self.scene {
            Scene::Ring { .. } => PlayfieldKind::Ring,
            Scene::Lines(_) => PlayfieldKind::Lines,
        }
    }

    /// Conversion details, present only for an approximate mapping.
    pub fn report(&self) -> Option<&Report> {
        self.mapping.as_ref().map(|(_, report)| report)
    }

    /// The renderer data, for drawing paths and converting canvas coordinates.
    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The current layout's note index, for density and time navigation.
    pub fn notes(&self) -> &NoteIndex {
        &self.notes
    }

    /// The preview's perfect judgments. Never a player's score.
    pub fn demo(&self) -> &Demo {
        &self.demo
    }

    /// Sound starts ordered by song time and timbre, including simultaneous gestures.
    pub fn cues(&self) -> Vec<Cue> {
        let mut cues: Vec<_> = self
            .demo
            .hits()
            .iter()
            .map(|hit| Cue {
                start: hit.start,
                judged: hit.at,
                is_path: matches!(
                    hit.target,
                    Target::Ring {
                        part: Part::Path(_),
                        ..
                    }
                ),
            })
            .collect();
        cues.sort_by(|a, b| a.start.total_cmp(&b.start).then(a.is_path.cmp(&b.is_path)));
        cues
    }

    pub(super) fn frame(&self, seconds: f64, rate: f64, preview: Preview) -> Frame {
        let picture = match &self.scene {
            Scene::Ring { scene, fingers } => Picture::Ring {
                notes: scene.preview_frame(seconds, preview),
                fingers: if preview.is_auto {
                    fingers.at(seconds)
                } else {
                    Vec::new()
                },
            },
            Scene::Lines(scene) => Picture::Lines {
                field: scene.preview_frame(seconds, preview),
                effects: if preview.is_auto {
                    scene.auto_effects(seconds, rate)
                } else {
                    Vec::new()
                },
            },
        };
        Frame {
            seconds,
            picture,
            demo: preview.is_auto.then(|| self.demo.at(seconds)),
        }
    }
}
