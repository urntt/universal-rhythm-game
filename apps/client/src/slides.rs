//! Slide paths and Touch targets in a transient falling layout.

use std::collections::{HashMap, HashSet};

use urg_converter::{LINE_Y, LaneTrack, MineLayout, Options, Report, SlideTarget, preview_lines};
use urg_library::local::{PathFlick, SlideStyle};
use urg_playback::{AutoFingers, Timeline};
use urg_renderer::lines::LineScene;
use urg_renderer::ring::RingScene;
use urg_urc::ObjectId;
use urg_urc::geometry::{Point, key_position};
use urg_urc::ring::{RingNoteKind, SpeedTarget};
use urg_wasm::{ApiError, Chart};

use crate::PlayerError;

/// The effective slide policy after resolving a mode and its own Flick preference.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SlidePreview {
    /// Follow the whole path on the main judgment line.
    Track,
    /// Follow the whole path on a secondary line above the main line.
    Floating,
    /// Show slides on the original ring.
    Original,
    /// Convert the path into separate Drags using the ordinary converter options.
    #[default]
    Independent,
    /// Replace each track with a Flick where it starts moving, leaving its head intact.
    StartFlick,
    /// Replace each track with a Flick at the final key, leaving its head intact.
    EndFlick,
}

impl SlidePreview {
    /// Resolve the active mapping without letting an inactive whole-track choice replace a head.
    pub fn resolve(style: SlideStyle, flick: PathFlick) -> Self {
        match (style, flick) {
            (SlideStyle::Independent, _) => Self::Independent,
            (SlideStyle::Original, _) => Self::Original,
            (_, PathFlick::Start) => Self::StartFlick,
            (_, PathFlick::End) => Self::EndFlick,
            (SlideStyle::Track, _) => Self::Track,
            (SlideStyle::Floating, _) => Self::Floating,
        }
    }
}

pub(crate) struct Path {
    pub track: LaneTrack,
    pub start: f64,
    pub end: f64,
    pub arms: Vec<Vec<Stop>>,
}

#[derive(Clone, Copy)]
pub(crate) struct Stop {
    pub time: f64,
    pub x: f64,
    pub distance: f64,
}

pub(crate) struct Firework {
    pub at: f64,
    pub point: Point,
    pub id: ObjectId,
}

pub(crate) struct Slides {
    pub mode: SlidePreview,
    pub fireworks: Vec<Firework>,
    pub paths: Vec<Path>,
    pub ring: Option<Box<(RingScene, AutoFingers)>>,
    pub sources: HashSet<ObjectId>,
    pub positions: HashMap<ObjectId, Point>,
    pub stars: HashSet<ObjectId>,
    targets: HashMap<ObjectId, usize>,
    hidden: HashSet<ObjectId>,
}

impl Slides {
    // Insert a vertex at each change of scroll speed. Projecting the two endpoints alone would
    // make the star get ahead of or fall behind the line when seeking across the change.
    pub fn project(&mut self, chart: &urg_urc::Chart, scene: &LineScene) {
        if self.ring.is_some() {
            return;
        }
        let timeline = Timeline::from_timing(&chart.timing);
        let mut cuts: Vec<f64> = chart
            .ring
            .iter()
            .flat_map(|ring| &ring.speed_changes)
            .filter(|event| event.target == SpeedTarget::Notes)
            .map(|event| timeline.seconds_at(event.beat))
            .collect();
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        let stop = |time: f64, x: f64| Stop {
            time,
            x,
            distance: scene.scroll_distance(0, time).unwrap_or_default(),
        };
        for path in &mut self.paths {
            for arm in std::mem::take(&mut path.track.arms) {
                let mut projected: Vec<Stop> = Vec::with_capacity(arm.len());
                for point in arm {
                    let time = path.start + (path.end - path.start) * point.elapsed;
                    if let Some(&last) = projected.last() {
                        let first = cuts.partition_point(|&cut| cut <= last.time);
                        for &cut in cuts[first..].iter().take_while(|&&cut| cut < time) {
                            let x = last.x + (point.x - last.x) * (cut - last.time) / (time - last.time);
                            projected.push(stop(cut, x));
                        }
                    }
                    projected.push(stop(time, point.x));
                }
                path.arms.push(projected);
            }
        }
    }

    // MajdataPlay dev places the second line one quarter of the approach distance above the first.
    pub fn line_y(&self) -> f64 {
        if self.mode == SlidePreview::Floating {
            LINE_Y + (450.0 - LINE_Y) * 0.25
        } else {
            LINE_Y
        }
    }

    pub fn effect_y(&self, id: ObjectId, ordinary_y: f64) -> f64 {
        if self.mode == SlidePreview::Floating && self.targets.contains_key(&id) {
            self.line_y()
        } else {
            ordinary_y
        }
    }

    pub fn prepare(
        source: &Chart,
        id: &str,
        options: &Options,
        mode: SlidePreview,
    ) -> Result<(Chart, Report, Self), PlayerError> {
        let target = match mode {
            SlidePreview::StartFlick => Some(SlideTarget::StartFlick),
            SlidePreview::EndFlick => Some(SlideTarget::EndFlick),
            SlidePreview::Independent => None,
            _ => Some(SlideTarget::Track),
        };
        let chart = source.chart(Some(id))?;
        let field = chart
            .ring
            .as_ref()
            .ok_or_else(|| PlayerError::NoPlayfield(id.to_owned()))?;
        // Original Slide heads are still pressed on the ring. Their hidden carriers must
        // retain the Tap cue even when Breaks on the falling line become Flicks.
        let mut input = std::borrow::Cow::Borrowed(field);
        if mode == SlidePreview::Original && options.breaks == urg_converter::BreakLayout::Flick {
            for (i, note) in field.notes.iter().enumerate() {
                if note.modifiers.is_break && matches!(note.kind, RingNoteKind::Slide { .. }) {
                    input.to_mut().notes[i].modifiers.is_break = false;
                }
            }
        }
        let layout = preview_lines(chart, &input, options, target).map_err(ApiError::from)?;
        // Merged Touches do not generate a hit. Schedule their fireworks by source beat, including the
        // full hold tail, so seeking across them never depends on a different note's settlement.
        let timeline = Timeline::from_timing(&chart.timing);
        let mut fireworks: Vec<_> = layout
            .fireworks
            .into_iter()
            .map(|f| Firework {
                at: timeline.seconds_at(f.beat),
                point: Point { x: f.x, y: f.y },
                id: f.target,
            })
            .collect();
        fireworks.sort_by(|a, b| a.at.total_cmp(&b.at));
        let mut generated = chart.clone();
        generated.lines = Some(layout.field);
        if options.mines == MineLayout::Block {
            urg_urc::noise::set_areas(&mut generated.extensions, &layout.areas);
        }
        let file = Chart::from_document(source.document().with_chart(generated));
        let mut targets = HashMap::new();
        let mut sources = HashSet::new();
        let mut hidden = HashSet::new();
        let mut positions = HashMap::new();
        let mut stars = HashSet::new();
        let slide_keys: HashMap<_, _> = field
            .notes
            .iter()
            .filter_map(|note| {
                let RingNoteKind::Slide { key, head, tracks } = &note.kind else {
                    return None;
                };
                Some((note.id, (*key, *head, tracks)))
            })
            .collect();
        let mut paths = Vec::with_capacity(layout.tracks.len());
        for track in layout.tracks {
            if let Some(&(key, head, tracks)) = slide_keys.get(&track.source) {
                if let Some(id) = track.head {
                    if head == urg_urc::ring::SlideHead::Star {
                        stars.insert(id);
                    }
                    positions.insert(id, key_position(key));
                }
                let end = tracks[track.track].segments.last().map_or(key, |segment| segment.end);
                positions.insert(track.target, key_position(end));
            }
            sources.insert(track.source);
            targets.insert(track.target, paths.len());
            if !track.arms.is_empty() {
                hidden.insert(track.target);
            }
            paths.push(Path {
                start: timeline.seconds_at(track.start),
                end: timeline.seconds_at(track.end),
                track,
                arms: Vec::new(),
            });
        }
        let ring = if mode == SlidePreview::Original && !sources.is_empty() {
            // Suppress the converted head, target and any purely visual Break marker together.
            hidden.extend(
                layout
                    .report
                    .origins
                    .iter()
                    .filter(|origin| sources.contains(&origin.source))
                    .map(|origin| origin.note),
            );
            Some(Box::new((
                source.ring_scene(Some(id), None, None)?,
                AutoFingers::new(chart),
            )))
        } else {
            None
        };
        Ok((
            file,
            layout.report,
            Self {
                mode,
                fireworks,
                paths,
                ring,
                sources,
                targets,
                hidden,
                positions,
                stars,
            },
        ))
    }

    pub fn gesture(&self, id: ObjectId) -> Option<&Path> {
        self.targets
            .get(&id)
            .filter(|_| self.hidden.contains(&id))
            .map(|&index| &self.paths[index])
    }

    pub fn hides(&self, id: ObjectId) -> bool {
        self.hidden.contains(&id)
    }
}
