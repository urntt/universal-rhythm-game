//! Falling gestures retained in a generated ring. Authored dual playfields always stay independent.

use std::collections::{HashMap, HashSet};

use urg_converter::{DragMapping, FlickMapping, GesturePlacement, KeptGesture, Options, Report, RingGestures};
use urg_library::local::{RingDrags, RingFlicks};
use urg_renderer::lines::{DrawnEffect, EffectClock, LineScene};
use urg_urc::ObjectId;
use urg_wasm::{ApiError, Chart};

use crate::PlayerError;

/// Apply the ordinary conversion choices and return the independent preview-only options.
/// An absent preference leaves that conversion option intact.
pub fn map_ring_gestures(options: &mut Options, flicks: Option<RingFlicks>, drags: Option<RingDrags>) -> RingGestures {
    let mut keep = RingGestures::default();
    match flicks {
        Some(RingFlicks::BreakEx) => options.flicks = FlickMapping::BreakEx,
        Some(RingFlicks::Break) => options.flicks = FlickMapping::Break,
        Some(RingFlicks::Ex) => options.flicks = FlickMapping::Ex,
        Some(RingFlicks::Tap) => options.flicks = FlickMapping::Tap,
        Some(RingFlicks::Key) => keep.flicks = GesturePlacement::Key,
        Some(RingFlicks::Line) => keep.flicks = GesturePlacement::Line,
        None => {}
    }
    match drags {
        Some(RingDrags::Slide) => options.drags = DragMapping::Slide,
        Some(RingDrags::Tap) => options.drags = DragMapping::Tap,
        Some(RingDrags::Key) => keep.drags = GesturePlacement::Key,
        Some(RingDrags::Line) => keep.drags = GesturePlacement::Line,
        None => {}
    }
    keep
}

#[derive(Default)]
pub(crate) struct Gestures {
    pub choices: RingGestures,
    pub entries: HashMap<ObjectId, KeptGesture>,
    pub simultaneous: HashSet<ObjectId>,
    pub visible: HashSet<usize>,
    pub lines: Option<Box<LineScene>>,
    flicks: HashMap<ObjectId, f64>,
}

/// The original judgment lines and retained notes displayed along with a generated ring.
#[derive(Debug, Clone, PartialEq)]
pub struct GestureFrame {
    /// Only lines carrying selected actions, in their original draw order.
    pub field: urg_renderer::lines::Frame,
    /// Impacts at the original notes' judgment positions.
    pub effects: Vec<DrawnEffect>,
}

impl Gestures {
    pub fn prepare(
        source: &Chart,
        id: &str,
        options: &Options,
        choices: RingGestures,
    ) -> Result<(Chart, Report, Self), PlayerError> {
        let chart = source.chart(Some(id))?;
        let field = chart
            .lines
            .as_ref()
            .ok_or_else(|| PlayerError::NoPlayfield(id.into()))?;
        let layout = urg_converter::preview_ring(chart, field, options, choices).map_err(ApiError::from)?;
        let mut generated = chart.clone();
        generated.ring = Some(layout.field);
        let mut keep = Self {
            choices,
            ..Self::default()
        };
        // Capture multi-note flags before pruning the line scene. The simultaneous partner
        // might become a ring Tap or a slide head and thus disappear from the remaining lines.
        let timeline = urg_playback::Timeline::from_timing(&chart.timing);
        let each = urg_renderer::lines::simultaneous_notes(field, &timeline);
        let beats: HashMap<_, _> = field
            .lines
            .iter()
            .flat_map(|line| &line.notes)
            .filter(|note| note.kind == urg_urc::line::LineNoteKind::Flick)
            .map(|note| (note.id, note.beat))
            .collect();
        for action in layout.gestures {
            if action.key.is_none() {
                keep.visible.insert(action.line);
            } else if let Some(&beat) = beats.get(&action.source) {
                keep.flicks.insert(action.target, timeline.seconds_at(beat));
            }
            if each.contains(&action.source) {
                keep.simultaneous.insert(action.target);
            }
            keep.entries.insert(action.target, action);
        }
        if keep.visible.is_empty() {
            generated.lines = None;
        } else if let Some(field) = &mut generated.lines {
            // Keep empty parents for transforms. Only real retained line notes keep their
            // source ID. A carrier on a key always has a newly allocated target ID.
            for line in &mut field.lines {
                line.notes.retain(|note| keep.entries.contains_key(&note.id));
            }
        }
        let file = Chart::from_document(source.document().with_chart(generated));
        if !keep.visible.is_empty() {
            keep.lines = Some(Box::new(file.line_scene(Some(id), None)?));
        }
        Ok((file, layout.report, keep))
    }

    pub fn contacts(&self, fingers: &urg_playback::AutoFingers, at: f64) -> Vec<urg_playback::Finger> {
        let mut contacts = fingers.at(at);
        for finger in &mut contacts {
            if let Some(start) = self.flicks.get(&finger.note) {
                let t = ((at - start) / urg_playback::PRESS_SECONDS).clamp(0.0, 1.0);
                let scale = 1.0 + 0.18 * (1.0 - (1.0 - t).powi(2));
                finger.point.x *= scale;
                finger.point.y *= scale;
            }
        }
        contacts
    }

    pub fn frame(
        &self,
        seconds: f64,
        rate: f64,
        preview: urg_renderer::Preview,
        clock: Option<&mut EffectClock>,
    ) -> Option<Box<GestureFrame>> {
        let scene = self.lines.as_deref()?;
        let mut field = scene.preview_frame(seconds, preview);
        field.lines.retain(|line| self.visible.contains(&line.line));
        for note in &mut field.notes {
            note.is_each = self.simultaneous.contains(&note.id);
        }
        let effects = if !preview.is_auto {
            Vec::new()
        } else if let Some(clock) = clock {
            scene.auto_effects_with_clock(seconds, rate, clock)
        } else {
            scene.auto_effects(seconds, rate)
        };
        Some(Box::new(GestureFrame { field, effects }))
    }
}
