//! Prepared layouts and deterministic frames for the two hosts.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use urg_converter::{Options, Report, TouchSide};
use urg_gameplay::demo::{Demo, State, Target};
use urg_gameplay::ring::Part;
use urg_library::local::HitGroup;
use urg_playback::{AutoFingers, Finger, NoteIndex};
use urg_renderer::Preview;
use urg_renderer::lines::{DrawnEffect, EffectClock, LineScene};
use urg_renderer::ring::{RingFrame, RingScene};
use urg_urc::ring::RingNoteKind;
use urg_urc::{ObjectId, PlayfieldKind};
use urg_wasm::{ApiError, Chart};

use crate::screen::Screen;
use crate::slides::Slides;
use crate::videos::Videos;
use crate::{PlayerError, SlidePreview};

/// The file names that Phira takes for its own three hit sounds, not for a file in the package (D816).
pub const BUILT_IN_HITSOUNDS: [(&str, Sound); 3] = [
    ("tap.mp3", Sound::Tap),
    ("flick.mp3", Sound::Flick),
    ("drag.mp3", Sound::Drag),
];

/// The most sounds of its own a chart may play, so a package naming a file per note can't fill memory (D816).
pub const MAX_HITSOUNDS: usize = 512;

/// One of the app's own hit sounds. A note of a judgment line sounds by its kind, as in Phira (D816).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sound {
    /// A Tap, the start of a Hold, or any ring note but a slide path.
    Tap,
    /// A slide path on the ring.
    Path,
    /// A Flick.
    Flick,
    /// A Drag.
    Drag,
}

impl Sound {
    /// The sound's number, which a host's list of sounds starts with.
    pub const fn code(self) -> u16 {
        self as u16
    }
}

/// The two hosts play the same note onsets, even when judgment occurs on release.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cue {
    /// When to sound the note or slide path, in song seconds.
    pub start: f64,
    /// When the preview awards the judgment.
    pub judged: f64,
    /// The app's own sound, which also plays in place of a package sound that can't be played.
    pub sound: Sound,
    /// Which action's relative level to apply, even if the chart names a different sound.
    pub group: HitGroup,
    /// The package's own sound for the note, as its place in [`View::hitsounds`] (D816).
    pub custom: Option<usize>,
}

impl Cue {
    /// Its sound as one number: the app's own sound's [`Sound::code`], or 4 and up for the package's sounds that
    /// `playable` says a host can play, by their place in [`View::hitsounds`].
    pub fn code(&self, playable: impl Fn(usize) -> bool) -> u16 {
        match self.custom {
            Some(index) if playable(index) => 4 + index as u16,
            _ => self.sound.code(),
        }
    }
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
        /// Original-line gestures selected for a generated ring, if any.
        gestures: Option<Box<crate::GestureFrame>>,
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

/// One piece of a Touch that a falling layout shows closing in on the Touch's own position (D806).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TouchPiece {
    /// Which side of the Touch the piece comes from.
    pub side: TouchSide,
    /// When the pieces meet, in song seconds.
    pub start: f64,
    /// When a Touch Hold ends, or `start` for a Touch.
    pub end: f64,
    /// Whether this is the piece that is judged; the other three only show.
    pub is_judged: bool,
    /// Whether the Touch is EACH in the ring it came from. The four pieces share their time with each other, so
    /// the falling layout's own EACH mark cannot tell.
    pub is_each: bool,
    /// Original Break and mine flags, shared by all four corners for skin selection.
    pub is_break: bool,
    /// A mine keeps its own sprites even though the falling layout has no mine mechanic.
    pub is_mine: bool,
    /// Whether the Touch is a protected (EX) one in the ring it came from (D828).
    pub is_ex: bool,
    /// Whether the Touch sets off a firework in the ring it came from, which marks its middle (D828).
    pub firework: bool,
    /// The color its notes are drawn in in place of their own: a mine's gray (D828).
    pub tint: Option<[u8; 3]>,
}

impl crate::RingPreview {
    fn apply(self, chart: &urg_urc::Chart) -> std::borrow::Cow<'_, urg_urc::Chart> {
        use urg_converter::transform::{Transform, transform_ring_note};

        let [x, y] = self.mirror.axes();
        let steps = i32::from(self.rotation.steps());
        let mut chart = std::borrow::Cow::Borrowed(chart);
        if (x || y || steps != 0)
            && let Some(ring) = &mut chart.to_mut().ring
        {
            // MajdataPlay mirrors the source first and then rotates the parsed keys. Only ring
            // objects move. A retained Flick or Drag still on its own line keeps the authored motion.
            for transform in [
                x.then_some(Transform::MirrorLeftRight),
                y.then_some(Transform::MirrorUpDown),
                (steps != 0).then_some(Transform::Rotate { steps }),
            ]
            .into_iter()
            .flatten()
            {
                for note in &mut ring.notes {
                    // Raw extension notes without a known position are left untouched.
                    transform_ring_note(note, transform);
                }
            }
        }
        chart
    }
}

impl crate::NoteMods {
    fn apply(self, chart: &mut urg_urc::Chart, gestures: &crate::gestures::Gestures) -> Result<(), PlayerError> {
        use urg_converter::transform::{NoteChange, change_notes};

        // A retained Flick or Drag drawn on a key uses a Tap only as its position carrier.
        // Keep its action and scoring semantics even when the surrounding Taps become Touches.
        let mut kept = HashMap::new();
        if !gestures.entries.is_empty() {
            for note in chart.ring.iter().flat_map(|ring| &ring.notes) {
                if gestures.entries.contains_key(&note.id) {
                    kept.insert(note.id, note.clone());
                }
            }
        }
        // MajdataPlay applies the flags to heads before it creates their replacement Touches.
        for change in [
            self.all_break.then_some(NoteChange::AllBreak),
            self.all_ex.then_some(NoteChange::AllEx),
            self.all_touch.then_some(NoteChange::AllTouch),
        ]
        .into_iter()
        .flatten()
        {
            change_notes(chart, change).map_err(ApiError::from)?;
        }
        if !kept.is_empty() {
            for note in chart.ring.iter_mut().flat_map(|ring| &mut ring.notes) {
                if let Some(carrier) = kept.remove(&note.id) {
                    *note = carrier;
                }
            }
        }
        Ok(())
    }
}

/// One native or derived layout for the selected difficulty.
pub struct View {
    scene: Scene,
    canvas: crate::canvas::Canvas,
    ring: crate::RingPreview,
    mods: crate::NoteMods,
    demo: Arc<Demo>,
    source_ring: Option<Arc<Demo>>,
    marks: crate::grades::RingMarks,
    area_presses: std::sync::OnceLock<[Vec<f64>; urg_urc::ring::TouchArea::COUNT]>,
    pub(crate) skin_counts: crate::skins::Counts,
    pub(crate) touch_counts: crate::skins::TouchCounts,
    pub(crate) grade_counts: std::sync::OnceLock<crate::skins::GradeCounts>,
    line_textures: crate::skins::LineTextures,
    notes: NoteIndex,
    mapping: Option<(Options, Report)>,
    pub(crate) slides: Option<Slides>,
    pub(crate) gestures: crate::gestures::Gestures,
    screen: Option<Screen>,
    videos: Option<Videos>,
    touch_pieces: HashMap<ObjectId, TouchPiece>,
    touch_holds: Arc<[[f64; 2]]>,
    eaches: HashMap<ObjectId, bool>,
    /// The notes of an approximated falling layout made from a protected (EX) ring note (D828).
    exes: HashSet<ObjectId>,
    // Only heads outside the ordinary Tap group need entries. Slide tracks share the head ID.
    head_groups: HashMap<ObjectId, HitGroup>,
    hitsounds: Vec<String>,
    sounds: HashMap<ObjectId, (Sound, Option<usize>)>,
    #[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
    clips: std::sync::Arc<[Option<crate::audio::Clip>]>,
}

impl View {
    pub(super) fn prepare(
        source: &Chart,
        id: &str,
        field: PlayfieldKind,
        layout: &crate::PreviewLayout,
        ring_score: Option<Arc<Demo>>,
    ) -> Result<Self, PlayerError> {
        let options = &layout.mapping;
        let slides = layout.slides;
        let keep = layout.gestures;
        let converted;
        let mut gestures = crate::gestures::Gestures::default();
        let native = source.chart(Some(id))?.has_playfield(field);
        let mods = if native && field == PlayfieldKind::Lines {
            Default::default()
        } else {
            layout.mods
        };
        // Transform the ring input once. The mapping, origins and Touch modifiers must all refer
        // to exactly the same notes, including any freshly allocated Slide-head replacements.
        let modified;
        let ring_input = if !native && field == PlayfieldKind::Lines && mods != Default::default() {
            let mut chart = source.chart(Some(id))?.clone();
            mods.apply(&mut chart, &gestures)?;
            modified = Chart::from_document(source.document().with_chart(chart));
            &modified
        } else {
            source
        };
        let (file, mapping, mut slides) = if native {
            (source, None, None)
        } else if field == PlayfieldKind::Lines {
            let (file, report, slides) = Slides::prepare(ring_input, id, options, slides)?;
            converted = file;
            (&converted, Some((*options, report)), Some(slides))
        } else if keep != Default::default() {
            let (file, report, layout) = crate::gestures::Gestures::prepare(source, id, options, keep)?;
            converted = file;
            gestures = layout;
            (&converted, Some((*options, report)), None)
        } else {
            let (file, report) = source.convert_selected(field, options, Some(id.to_owned()))?;
            converted = file;
            (&converted, Some((*options, report)), None)
        };
        let ring = if field == PlayfieldKind::Ring {
            layout.ring
        } else {
            Default::default()
        };
        let mut prepared = ring.apply(file.chart(Some(id))?);
        if field == PlayfieldKind::Ring && mods != Default::default() {
            mods.apply(prepared.to_mut(), &gestures)?;
        }
        if ring != Default::default() && !gestures.entries.is_empty() {
            for note in prepared.ring.iter().flat_map(|ring| &ring.notes) {
                if let RingNoteKind::Tap { key, .. } = note.kind
                    && let Some(action) = gestures.entries.get_mut(&note.id)
                {
                    action.key = Some(key);
                }
            }
        }
        let chart = prepared.as_ref();
        let missing = || PlayerError::NoPlayfield(id.to_owned());
        let mut demo = if gestures.lines.is_some() {
            Demo::ring_with_line_gestures(chart)
        } else {
            Demo::new(chart, field)
        }
        .ok_or_else(missing)?;
        let notes = if gestures.lines.is_some() {
            Some(NoteIndex::new(chart))
        } else if let Some(slides) = &slides {
            let start = |id| slides.gesture(id).map(|p| p.start);
            demo = demo.with_gesture_starts(start);
            NoteIndex::for_gestures(chart, field, start)
        } else {
            NoteIndex::for_playfield(chart, field)
        }
        .ok_or_else(missing)?;
        let scene = match field {
            PlayfieldKind::Ring => {
                let mut scene = RingScene::new(chart, Default::default()).ok_or_else(missing)?;
                if gestures.lines.is_some() {
                    scene = scene.with_other_heads(
                        demo.hits()
                            .iter()
                            .filter_map(|hit| matches!(hit.target, Target::Line { .. }).then_some(hit.start)),
                    );
                }
                Scene::Ring {
                    scene: Box::new(scene),
                    fingers: AutoFingers::new(chart),
                }
            }
            // An approximated layout leaves no Touch hovering (D806), so it marks no judgment places (D793).
            PlayfieldKind::Lines => Scene::Lines(Box::new(file.line_scene(Some(id), None)?)),
        };
        if let (Scene::Lines(scene), Some(slides)) = (&scene, &mut slides) {
            slides.project(chart, scene);
        }
        let screen = Screen::of(source, source.document(), chart.timing.offset.to_f64());
        // Only a chart shown as written has the lines that videos are placed by (D810).
        let videos = (field == PlayfieldKind::Lines && mapping.is_none())
            .then(|| Videos::of(source, source.document(), chart.timing.offset.to_f64()))
            .flatten();
        // A falling layout approximated from a ring chart marks EACH where the ring does (D806). Its own marks
        // would count the four pieces of a Touch, and Break markers, as notes at the same time.
        let mut touch_holds = Arc::default();
        let (touch_pieces, eaches, exes, head_groups) = match (&mapping, &scene) {
            (Some((_, report)), Scene::Lines(_)) => {
                let original = ring_input.ring_scene(Some(id), None, None)?;
                touch_holds = merged_holds(&original);
                let ring = original.eaches();
                let heads = heads(chart);
                // Only a head is EACH in the ring: a slide's Drags and Flicks are not.
                let eaches: HashMap<_, _> = report
                    .origins
                    .iter()
                    .filter(|origin| origin.chart == id && heads.contains(&origin.note))
                    .map(|origin| (origin.note, ring.contains(&origin.source)))
                    .collect();
                // A protected note keeps its halo, and a Touch with a firework its mark, in the falling view, which
                // has neither (D828).
                let ring_notes = ring_input.chart(Some(id))?.ring.iter().flat_map(|ring| &ring.notes);
                let made_from = |pick: &dyn Fn(&urg_urc::ring::RingNote) -> bool| -> HashSet<ObjectId> {
                    let sources: HashSet<_> = ring_notes
                        .clone()
                        .filter(|note| pick(note))
                        .map(|note| note.id)
                        .collect();
                    report
                        .origins
                        .iter()
                        .filter(|origin| origin.chart == id && sources.contains(&origin.source))
                        .map(|origin| origin.note)
                        .collect()
                };
                let mut exes = made_from(&|note| note.modifiers.is_ex && !note.modifiers.is_mine);
                if let Some(slides) = &slides {
                    for path in &slides.paths {
                        if path.track.modifiers.is_ex {
                            exes.insert(path.track.target);
                        } else {
                            exes.remove(&path.track.target);
                        }
                    }
                }
                let fireworks = made_from(&|note| {
                    matches!(
                        note.kind,
                        RingNoteKind::Touch { firework: true, .. } | RingNoteKind::TouchHold { firework: true, .. }
                    )
                });
                let groups: HashMap<_, _> = ring_notes.clone().filter_map(head_group).collect();
                let head_groups = report
                    .origins
                    .iter()
                    .filter(|origin| origin.chart == id && heads.contains(&origin.note))
                    .filter_map(|origin| Some((origin.note, *groups.get(&origin.source)?)))
                    .collect();
                let modifiers: HashMap<_, _> = ring_notes
                    .filter(|note| matches!(note.kind, RingNoteKind::Touch { .. } | RingNoteKind::TouchHold { .. }))
                    .map(|note| (note.id, note.modifiers))
                    .collect();
                let sources = report
                    .origins
                    .iter()
                    .filter(|origin| origin.chart == id)
                    .filter_map(|origin| Some((origin.note, *modifiers.get(&origin.source)?)))
                    .collect();
                (
                    touch_pieces(chart, &eaches, &sources, &fireworks),
                    eaches,
                    exes,
                    head_groups,
                )
            }
            (_, Scene::Ring { scene, .. }) => {
                touch_holds = merged_holds(scene);
                let groups = chart
                    .ring
                    .iter()
                    .flat_map(|ring| &ring.notes)
                    .filter_map(head_group)
                    .collect();
                (HashMap::new(), HashMap::new(), HashSet::new(), groups)
            }
            _ => Default::default(),
        };
        let hitsounds = hitsounds(source, source.chart(Some(id))?);
        // A retained action keeps its source sound even when drawn on a new ring key.
        let sounds = if field == PlayfieldKind::Lines && mapping.is_none() {
            line_sounds(chart, &hitsounds)
        } else if !gestures.entries.is_empty() {
            let source = line_sounds(source.chart(Some(id))?, &hitsounds);
            gestures
                .entries
                .values()
                .filter_map(|action| source.get(&action.source).map(|&sound| (action.target, sound)))
                .collect()
        } else {
            HashMap::new()
        };
        let mut view = Self {
            canvas: if native && field == PlayfieldKind::Lines {
                crate::canvas::Canvas::new(source)
            } else {
                crate::canvas::Canvas::default()
            },
            touch_counts: crate::skins::TouchCounts::default(),
            grade_counts: std::sync::OnceLock::new(),
            area_presses: std::sync::OnceLock::new(),
            skin_counts: crate::skins::counts(
                chart,
                &scene,
                mapping.is_some().then_some(&eaches),
                &touch_pieces,
                &gestures,
            ),
            line_textures: if field == PlayfieldKind::Lines {
                crate::skins::LineTextures::prepare(chart, source)
            } else if gestures.lines.is_some() {
                crate::skins::LineTextures::for_gestures(chart, source, &gestures.visible)
            } else {
                crate::skins::LineTextures::default()
            },
            gestures,
            scene,
            ring,
            mods,
            marks: if field == PlayfieldKind::Ring {
                crate::grades::RingMarks::prepare(chart, &demo)
            } else {
                crate::grades::RingMarks::default()
            },
            demo: Arc::new(demo),
            source_ring: if !native && field == PlayfieldKind::Lines {
                Some(match ring_score {
                    Some(score) => score,
                    None => Arc::new(Demo::new(ring_input.chart(Some(id))?, PlayfieldKind::Ring).ok_or_else(missing)?),
                })
            } else {
                None
            },
            notes,
            mapping,
            slides,
            screen,
            videos,
            touch_pieces,
            touch_holds,
            eaches,
            exes,
            head_groups,
            #[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
            clips: if sounds.is_empty() {
                std::sync::Arc::new([])
            } else {
                hitsounds
                    .iter()
                    .map(|path| {
                        let bytes = source.file_bytes(path)?;
                        crate::audio::Clip::decode(bytes.into()).ok()
                    })
                    .collect()
            },
            hitsounds,
            sounds,
        };
        let lines = view.line_textures.count();
        if lines > 0 {
            view.skin_counts.record(&[crate::skins::LineTextures::SLOT], lines);
        }
        view.count_sound_slots();
        view.count_impacts();
        Ok(view)
    }

    /// The selected layout's line artwork, prepared independently of the current skin.
    pub fn line_textures(&self) -> &crate::skins::LineTextures {
        &self.line_textures
    }

    /// The package's own hit sounds, decoded in the order of [`Self::hitsounds`], each `None` where the file can't
    /// be played or no note of this layout plays it (D816).
    #[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
    pub fn clips(&self) -> std::sync::Arc<[Option<crate::audio::Clip>]> {
        self.clips.clone()
    }

    /// The package's own hit sounds that this layout plays and the host can't, by path. A skin recording or
    /// the built-in tone plays instead.
    #[cfg(all(feature = "desktop", not(target_arch = "wasm32")))]
    pub fn unplayable_hitsounds(&self) -> Vec<&str> {
        if self.sounds.is_empty() {
            return Vec::new();
        }
        let clips = self.clips.iter().map(Option::is_some).chain(std::iter::repeat(false));
        self.hitsounds
            .iter()
            .zip(clips)
            .filter(|(_, playable)| !playable)
            .map(|(path, _)| path.as_str())
            .collect()
    }

    /// The paths of the package files that the chart's notes play as their hit sounds, in the order that
    /// [`Cue::custom`] counts. The same for both layouts of a difficulty (D816).
    pub fn hitsounds(&self) -> &[String] {
        &self.hitsounds
    }

    pub(super) fn matches(&self, field: PlayfieldKind, layout: &crate::PreviewLayout) -> bool {
        let options = &layout.mapping;
        let slides = layout.slides;
        let keep = layout.gestures;
        // Do not rebuild a displayed Ring or restart its audio plan when only Falling preferences change.
        // Conversely a choice of Ring keys cannot change the density or the cue list of a Falling view.
        self.field() == field
            && (field != PlayfieldKind::Ring || self.ring == layout.ring)
            && ((field == PlayfieldKind::Lines && self.mapping.is_none()) || self.mods == layout.mods)
            && self.mapping.as_ref().is_none_or(|(used, _)| {
                if field == PlayfieldKind::Ring && self.gestures.choices != keep {
                    return false;
                }
                if field == PlayfieldKind::Lines
                    && self.slides.as_ref().map_or(SlidePreview::Independent, |s| s.mode) != slides
                {
                    return false;
                }
                let relevant = |mapping: &Options| match field {
                    PlayfieldKind::Ring => Options {
                        strategy: mapping.strategy,
                        lanes: mapping.lanes,
                        lane_width: mapping.lane_width,
                        drags: mapping.drags,
                        flicks: mapping.flicks,
                        ..Options::default()
                    },
                    PlayfieldKind::Lines => Options {
                        strategy: mapping.strategy,
                        touches: mapping.touches,
                        stars: mapping.stars,
                        breaks: mapping.breaks,
                        slide_flicks: if slides == SlidePreview::Independent {
                            mapping.slide_flicks
                        } else {
                            Default::default()
                        },
                        mines: mapping.mines,
                        ..Options::default()
                    },
                };
                relevant(used) == relevant(options)
            })
    }

    /// The piece of a converging Touch that note `id` of an approximated falling layout is, if it is one (D806).
    pub fn touch_piece(&self, id: ObjectId) -> Option<&TouchPiece> {
        self.touch_pieces.get(&id)
    }

    /// Original gesture and location for one target in a generated ring.
    pub fn ring_gesture(&self, id: ObjectId) -> Option<&urg_converter::KeptGesture> {
        self.gestures.entries.get(&id)
    }

    /// Whether note `id` of an approximated falling layout was made from a protected (EX) ring note (D828).
    pub fn is_ex(&self, id: ObjectId) -> bool {
        self.exes.contains(&id)
    }

    /// Whether note `id` of an approximated falling layout is EACH, as the ring it came from marks its head (D806),
    /// or `None` for a native layout, which keeps the renderer's own marks. A note that stands for no head, as a
    /// slide's Drag or a decoration, is not EACH.
    pub fn is_each(&self, id: ObjectId) -> Option<bool> {
        let approximated = self.mapping.is_some() && matches!(self.scene, Scene::Lines(_));
        approximated.then(|| self.eaches.get(&id).copied().unwrap_or(false))
    }

    /// The package's screen effects, if it has any (D796).
    pub fn screen(&self) -> Option<&Screen> {
        self.screen.as_ref()
    }

    /// The package's videos, if it has any and the chart is shown as written (D810).
    pub fn videos(&self) -> Option<&Videos> {
        self.videos.as_ref()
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

    /// Lines for the current stage size, with a Phira package's aspect ratio applied to its native layout.
    /// Mapped views and raw charts keep their own dimensions. A ring has no line canvas.
    #[must_use]
    pub fn lines_for(&self, size: [f64; 2]) -> Option<std::borrow::Cow<'_, LineScene>> {
        self.lines_with_aspect(size, urg_library::local::LineAspect::Chart)
    }

    /// Apply an aspect preference when the current view is natively falling. An eight-lane
    /// approximation keeps the dimensions used by its converted Touch paths and Slide guides.
    #[must_use]
    pub fn lines_with_aspect(
        &self,
        size: [f64; 2],
        aspect: urg_library::local::LineAspect,
    ) -> Option<std::borrow::Cow<'_, LineScene>> {
        match self.scene() {
            Scene::Lines(scene) if self.report().is_some() => Some(std::borrow::Cow::Borrowed(scene)),
            Scene::Lines(scene) => Some(self.canvas.project(scene, size, aspect)),
            Scene::Ring { .. } => None,
        }
    }

    pub(crate) fn clips_lines(&self, aspect: urg_library::local::LineAspect) -> bool {
        self.report().is_none() && self.canvas.bounded(aspect)
    }

    /// Whether the notes are drawn on the ring, where MajdataPlay's tap speed sets how fast they come (D813).
    pub fn is_ring(&self) -> bool {
        matches!(self.scene, Scene::Ring { .. })
    }

    /// The current layout's note index, for density and time navigation.
    pub fn notes(&self) -> &NoteIndex {
        &self.notes
    }

    /// The preview's perfect judgments. Never a player's score.
    pub fn demo(&self) -> &Demo {
        &self.demo
    }

    pub(super) fn ring_score(&self, mods: crate::NoteMods) -> Option<Arc<Demo>> {
        if self.mods != mods {
            return None;
        }
        if self.is_ring() && self.mapping.is_none() {
            Some(self.demo.clone())
        } else {
            self.source_ring.clone()
        }
    }

    /// Keep converted Drags and Touch pieces out of source achievement. Only the HUD reads
    /// this timeline. The active layout still owns its sound cues, judgments and contacts.
    pub(crate) fn source_readings(&self, seconds: f64) -> Option<State> {
        self.source_ring.as_ref().map(|demo| demo.at(seconds))
    }

    /// Each simulated switch goes down once until the last overlapping center leaves it.
    /// Keep song times so that seeking, pausing or changing the renderer cannot retrigger a hold.
    pub(crate) fn area_presses(&self, fingers: &AutoFingers) -> &[Vec<f64>; urg_urc::ring::TouchArea::COUNT] {
        self.area_presses.get_or_init(|| {
            let mut visits = std::array::from_fn(|_| Vec::new());
            fingers.visit_areas(urg_gameplay::ring::touch::AUTO_STEP, |area, start, end| {
                visits[area.ordinal()].push((start, end));
            });
            visits.map(|mut spans| {
                spans.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let mut released = f64::NEG_INFINITY;
                let mut starts = Vec::new();
                for (start, end) in spans {
                    if start >= released && starts.last() != Some(&start) {
                        starts.push(start);
                    }
                    released = released.max(end);
                }
                starts
            })
        })
    }

    /// Ring feedback for the current mapping, independent of the running score.
    pub fn ring_marks(&self) -> &crate::grades::RingMarks {
        &self.marks
    }

    /// The fireworks of a mapped falling view, centered on a Touch or Touch Hold at settlement.
    /// The points are in the generated line canvas. Authored charts own their original effects.
    pub fn line_fireworks(&self, seconds: f64, rate: f64) -> Vec<urg_renderer::ring::DrawnFirework> {
        let Some(slides) = &self.slides else { return Vec::new() };
        let life = urg_renderer::ring::FIREWORK_DURATION * rate;
        if slides.fireworks.is_empty() || !life.is_finite() || life <= 0.0 || !seconds.is_finite() {
            return Vec::new();
        }
        let first = slides.fireworks.partition_point(|f| f.at <= seconds - life);
        slides.fireworks[first..]
            .iter()
            .take_while(|f| f.at <= seconds)
            .map(|f| urg_renderer::ring::DrawnFirework {
                id: f.id,
                point: f.point,
                progress: (seconds - f.at) / life,
            })
            .collect()
    }

    /// Disjoint spans of sustained Touch Hold audio, including holds merged into an on-line attack.
    /// Times are in song seconds. The release boundary is exclusive.
    pub fn touch_holds(&self) -> Arc<[[f64; 2]]> {
        self.touch_holds.clone()
    }

    /// One sound per simultaneous burst. A merged Touch can have no separate hit to attach a sound to.
    pub fn firework_times(&self) -> Vec<f64> {
        let mut times: Vec<_> = match &self.scene {
            Scene::Ring { scene, .. } => scene.firework_events().map(|(_, _, at)| at).collect(),
            Scene::Lines(_) => self
                .slides
                .iter()
                .flat_map(|s| s.fireworks.iter().map(|f| f.at))
                .collect(),
        };
        times.sort_unstable_by(f64::total_cmp);
        times.dedup();
        times
    }

    /// Sound starts ordered by song time and timbre, including simultaneous gestures.
    pub fn cues(&self) -> Vec<Cue> {
        let mut cues: Vec<_> = self.unsorted_cues().collect();
        cues.sort_by(|a, b| {
            a.start
                .total_cmp(&b.start)
                .then(a.sound.cmp(&b.sound))
                .then(a.custom.cmp(&b.custom))
        });
        cues
    }

    pub(crate) fn unsorted_cues(&self) -> impl Iterator<Item = Cue> + '_ {
        self.demo.hits().iter().map(|hit| {
            let (sound, custom) = match hit.target {
                Target::Line { .. } if self.slides.as_ref().is_some_and(|s| s.gesture(hit.id).is_some()) => {
                    (Sound::Path, None)
                }
                Target::Ring {
                    part: Part::Path(_), ..
                } => (Sound::Path, None),
                Target::Ring { .. } => self.sounds.get(&hit.id).copied().unwrap_or((Sound::Tap, None)),
                Target::Line { kind, .. } => self.sounds.get(&hit.id).copied().unwrap_or((kind_sound(kind), None)),
            };
            let action = match hit.target {
                Target::Line { kind, .. } => Some(kind),
                Target::Ring { .. } => self.ring_gesture(hit.id).map(|gesture| gesture.kind),
            };
            let group = match action {
                _ if sound == Sound::Path => HitGroup::Slide,
                // The judged corner of a converging Touch is encoded as a Drag on a helper line.
                _ if self.touch_pieces.contains_key(&hit.id) => {
                    self.head_groups.get(&hit.id).copied().unwrap_or(HitGroup::Touch)
                }
                Some(urg_urc::line::LineNoteKind::Flick) => HitGroup::Flick,
                Some(urg_urc::line::LineNoteKind::Drag) => HitGroup::Drag,
                _ => self.head_groups.get(&hit.id).copied().unwrap_or(HitGroup::Tap),
            };
            Cue {
                start: hit.start,
                judged: hit.at,
                sound,
                group,
                custom,
            }
        })
    }

    pub(super) fn frame(
        &self,
        seconds: f64,
        rate: f64,
        preview: Preview,
        motion: urg_renderer::ring::RingMotion,
        clock: Option<&mut EffectClock>,
        lines: Option<&LineScene>,
    ) -> Frame {
        let picture = match &self.scene {
            Scene::Ring { scene, fingers } => Picture::Ring {
                notes: scene.preview_with_motion(seconds, preview, motion),
                gestures: self.gestures.frame(seconds, rate, preview, clock),
                fingers: if preview.is_auto {
                    self.gestures.contacts(fingers, seconds)
                } else {
                    Vec::new()
                },
            },
            Scene::Lines(scene) => {
                let scene = lines.unwrap_or(scene);
                Picture::Lines {
                    field: scene.preview_frame(seconds, preview),
                    effects: if !preview.is_auto {
                        Vec::new()
                    } else if let Some(clock) = clock {
                        scene.auto_effects_with_clock(seconds, rate, clock)
                    } else {
                        scene.auto_effects(seconds, rate)
                    },
                }
            }
        };
        Frame {
            seconds,
            picture,
            demo: preview.is_auto.then(|| self.demo.at(seconds)),
        }
    }
}

// The pieces of every Touch the conversion made converge (D806). The helper lines are reused by later Touches,
// so each piece is found by its note. Only the judged piece of a Touch Hold lasts, so the four pieces of one Touch,
// on lines of the same set at the same beat, share its end.
fn touch_pieces(
    chart: &urg_urc::Chart,
    eaches: &HashMap<ObjectId, bool>,
    sources: &HashMap<ObjectId, urg_urc::ring::NoteModifiers>,
    fireworks: &HashSet<ObjectId>,
) -> HashMap<ObjectId, TouchPiece> {
    let mut pieces = HashMap::new();
    let Some(playfield) = &chart.lines else {
        return pieces;
    };
    let seconds = |beat| chart.timing.audio_seconds_at(beat).map(|time| time.to_f64());
    let set = |name: &str| name.rsplit_once(' ').map(|(set, _)| set.to_owned());
    // The end and the EACH mark of each Touch, which only its judged piece carries.
    let mut touches = HashMap::new();
    for line in &playfield.lines {
        if TouchSide::of_line(&line.name).is_none() {
            continue;
        }
        for note in &line.notes {
            let (end, each, modifiers) = touches.entry((set(&line.name), note.beat)).or_insert((
                note.end_beat,
                false,
                urg_urc::ring::NoteModifiers::default(),
            ));
            if let Some(source) = sources.get(&note.id) {
                *modifiers = *source;
            }
            *end = (*end).max(note.end_beat);
            *each |= eaches.get(&note.id).copied().unwrap_or(false);
        }
    }
    for line in &playfield.lines {
        let Some(side) = TouchSide::of_line(&line.name) else {
            continue;
        };
        for note in &line.notes {
            let (end, is_each, modifiers) = touches[&(set(&line.name), note.beat)];
            let (Ok(start), Ok(end)) = (seconds(note.beat), seconds(end)) else {
                continue;
            };
            let piece = TouchPiece {
                side,
                start,
                end: end.max(start),
                is_judged: !note.is_fake,
                is_each,
                is_break: modifiers.is_break,
                is_mine: modifiers.is_mine,
                is_ex: modifiers.is_ex && !modifiers.is_mine,
                firework: fireworks.contains(&note.id),
                tint: note.tint,
            };
            pieces.insert(note.id, piece);
        }
    }
    pieces
}

// MajdataPlay has one rising voice while any Touch Hold is pressed. A later overlapping
// hold must not restart that voice or be cut short when the first finger lifts.
fn merged_holds(scene: &RingScene) -> Arc<[[f64; 2]]> {
    let mut spans: Vec<_> = scene.auto_touch_holds().collect();
    spans.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]));
    spans.dedup_by(|next, current| {
        if next[0] > current[1] {
            return false;
        }
        current[1] = current[1].max(next[1]);
        true
    });
    spans.into()
}

// Match the order in MajdataPlay's PlayTapSound. Classify after applying modifiers, before selecting a recording.
fn head_group(note: &urg_urc::ring::RingNote) -> Option<(ObjectId, HitGroup)> {
    let group = if note.modifiers.is_break {
        HitGroup::Break
    } else if note.modifiers.is_ex {
        HitGroup::Ex
    } else if matches!(note.kind, RingNoteKind::Touch { .. } | RingNoteKind::TouchHold { .. }) {
        HitGroup::Touch
    } else {
        return None;
    };
    Some((note.id, group))
}

fn kind_sound(kind: urg_urc::line::LineNoteKind) -> Sound {
    match kind {
        urg_urc::line::LineNoteKind::Tap | urg_urc::line::LineNoteKind::Hold => Sound::Tap,
        urg_urc::line::LineNoteKind::Flick => Sound::Flick,
        urg_urc::line::LineNoteKind::Drag => Sound::Drag,
    }
}

/// The files that the chart's line notes name as hit sounds and that the package holds, sorted and each once, at
/// most [`MAX_HITSOUNDS`]. Phira's own three names stay its own sounds even when the package has such a file.
fn hitsounds(source: &Chart, chart: &urg_urc::Chart) -> Vec<String> {
    let mut paths: Vec<&str> = chart
        .lines
        .iter()
        .flat_map(|field| &field.lines)
        .flat_map(|line| &line.notes)
        .filter_map(|note| note.hitsound.as_deref())
        .filter(|path| BUILT_IN_HITSOUNDS.iter().all(|(name, _)| name != path))
        .filter(|path| source.file_bytes(path).is_some())
        .collect();
    paths.sort_unstable();
    paths.dedup();
    paths.truncate(MAX_HITSOUNDS);
    paths.into_iter().map(str::to_owned).collect()
}

/// What each line note plays: one of Phira's three names, a file of the package, or by its kind when it names
/// neither or a file the package lacks.
fn line_sounds(chart: &urg_urc::Chart, hitsounds: &[String]) -> HashMap<ObjectId, (Sound, Option<usize>)> {
    let notes = chart
        .lines
        .iter()
        .flat_map(|field| &field.lines)
        .flat_map(|line| &line.notes);
    notes
        .map(|note| {
            let named = note.hitsound.as_deref();
            let sound = named
                .and_then(|path| BUILT_IN_HITSOUNDS.iter().find(|(name, _)| *name == path))
                .map_or(kind_sound(note.kind), |(_, sound)| *sound);
            let custom = named.and_then(|path| hitsounds.binary_search_by(|known| known.as_str().cmp(path)).ok());
            (note.id, (sound, custom))
        })
        .collect()
}

// The notes of a falling layout approximated from a ring chart that stand for a head in the ring: its Taps and
// Holds, and the judged piece of each converging Touch.
fn heads(chart: &urg_urc::Chart) -> std::collections::HashSet<ObjectId> {
    use urg_urc::line::LineNoteKind;
    let Some(playfield) = &chart.lines else {
        return Default::default();
    };
    playfield
        .lines
        .iter()
        .flat_map(|line| {
            let is_touch = TouchSide::of_line(&line.name).is_some();
            line.notes.iter().filter(move |note| {
                !note.is_fake && (is_touch || matches!(note.kind, LineNoteKind::Tap | LineNoteKind::Hold))
            })
        })
        .map(|note| note.id)
        .collect()
}
